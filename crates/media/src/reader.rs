#[cfg(target_os = "macos")]
use crate::surface::Buffer;
#[cfg(windows)]
use crate::surface::DecodedBuffer as Buffer;
use crate::{
  native::{Handle, Stamp, failure},
  panorama::Recording,
};
use anyhow::{Context, Result, ensure};
#[cfg(target_os = "macos")]
use objc2_core_foundation::CFRetained;
#[cfg(target_os = "macos")]
use objc2_core_video::CVPixelBuffer as NativeFrame;
#[cfg(windows)]
type NativeFrame = c_void;
#[cfg(target_os = "macos")]
use crate::native::path_bytes;
use review_core::{MediaKind, Size, Time};
use review_render::{Gpu, Input};
use review_storage::{DecoderStream, Member};
use std::{
  ffi::c_void,
  path::Path,
  ptr::{self, NonNull},
  sync::Arc,
};

/// Time spent in sequential parts of a video request. A held sample may
/// produce an input without a new decode or a seek.
#[derive(Clone, Copy, Debug, Default, serde::Serialize)]
pub struct ReaderCost {
  pub cursor_us: u64,
  pub seeks: u32,
  pub seek_us: u64,
  pub decoded: u32,
  pub read_us: u64,
  pub import_us: u64,
  #[cfg(windows)]
  pub upload: review_render::UploadCost,
  pub fallbacks: u32,
}

pub(crate) fn timed<T>(counter: Option<&mut u64>, f: impl FnOnce() -> T) -> T {
  let Some(counter) = counter else { return f() };
  let start = std::time::Instant::now();
  let value = f();
  *counter += start.elapsed().as_micros() as u64;
  value
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct Info {
  duration: Stamp,
  width: u32,
  height: u32,
  audio: u32,
  video: u32,
  transform: [f64; 4],
  matrix: u32,
  pixel_format: u32,
  proxy_eligible: u32,
}

#[cfg(windows)]
#[repr(C)]
struct MediaInput {
  context: *const c_void,
  length: i64,
  read_at: unsafe extern "C" fn(*const c_void, u64, *mut u8, i32) -> i32,
}

#[cfg(windows)]
unsafe extern "C" fn read_at(context: *const c_void, offset: u64, data: *mut u8, size: i32) -> i32 {
  if context.is_null() || data.is_null() || size <= 0 {
    return -1;
  }
  // SAFETY: The descriptor passed at open refers to the Arc retained by
  // every Video, including siblings. AVIO lends a writable buffer for this
  // callback only. No I/O operation keeps that buffer after the return.
  let file = unsafe { &*context.cast::<DecoderStream>() };
  let out = unsafe { std::slice::from_raw_parts_mut(data, size as usize) };
  std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
    file.read_into_at(offset, out).map_or(-1, |n| n as i32)
  }))
  .unwrap_or(-1)
}

unsafe extern "C" {
  fn rv_read_audio(
    handle: *mut c_void,
    start: i64,
    frames: u32,
    dest: *mut f32,
    message: *mut u8,
  ) -> i32;
  fn rv_source_cursor(handle: *mut c_void) -> *mut c_void;
  fn rv_source_open(
    #[cfg(windows)] input: *const MediaInput,
    #[cfg(target_os = "macos")] path: *const std::ffi::c_char,
    panorama: u32,
    info: *mut Info,
    front: *mut *mut c_void,
    message: *mut u8,
  ) -> *mut c_void;
  fn rv_neighbors(
    handle: *mut c_void,
    at: Stamp,
    prior: *mut Stamp,
    next: *mut Stamp,
    step: *mut Stamp,
  ) -> i32;
  fn rv_seek(handle: *mut c_void, at: Stamp, pixel_format: u32, message: *mut u8) -> i32;
  fn rv_next(
    handle: *mut c_void,
    #[cfg(windows)] through: Stamp,
    pts: *mut Stamp,
    buffer: *mut *mut NativeFrame,
    message: *mut u8,
  ) -> i32;
}

/// Actual adjacent presentation times for an indexed video. The cadence
/// guides playback sampling only. It is independent of either neighbor.
#[derive(Debug, Clone, Copy)]
pub struct FrameTimes {
  pub current: Time,
  pub previous: Option<Time>,
  pub next: Option<Time>,
  pub cadence: Option<Time>,
}

struct Decoded {
  at: Time,
  pixels: Buffer,
}

/// A reader owns a presentation-order cursor and one lookahead frame. It
/// never stores a list of decoded pictures proportional to the file length.
pub struct Video {
  // Drop the decoder before releasing the file its callbacks borrow.
  handle: Handle,
  input: Arc<DecoderStream>,
  info: Info,
  current: Option<Decoded>,
  next: Option<Decoded>,
  ended: bool,
  last: Option<Time>,
  pair: Option<Box<Pair>>,
}

struct Pair {
  front: Video,
  recording: Arc<Recording>,
}

impl Video {
  pub fn open(path: &Path) -> Result<Self> {
    let (file, stamp) = Member::resolve(path)?;
    Self::open_member(&file, stamp)
  }

  pub(crate) fn open_member(file: &Member, stamp: review_storage::Stamp) -> Result<Self> {
    let input = Arc::new(file.open_blocking(stamp)?.into_stream());
    let panorama = file
      .name()
      .extension()
      .is_some_and(|ext| ext.eq_ignore_ascii_case("osv"));
    #[cfg(windows)]
    let descriptor = MediaInput {
      context: Arc::as_ptr(&input).cast(),
      length: input
        .file()
        .len()
        .try_into()
        .context("Media exceeds the decoder offset range")?,
      read_at,
    };
    #[cfg(target_os = "macos")]
    let name = path_bytes(
      file
        .local_path()
        .context("This recording needs a mounted folder on macOS")?,
    )?;
    let mut front = ptr::null_mut();
    let mut info = Info::default();
    let mut message = [0; 512];
    // SAFETY: Native code copies the descriptor on open and retains only
    // the shared input pointer. Output slots live through the call.
    // A successful open transfers one retained source for each video eye.
    let raw = unsafe {
      rv_source_open(
        #[cfg(windows)]
        &descriptor,
        #[cfg(target_os = "macos")]
        name.as_ptr(),
        panorama as u32,
        &mut info,
        &mut front,
        message.as_mut_ptr(),
      )
    };
    let handle = Handle(NonNull::new(raw).ok_or_else(|| failure(&message))?);
    let front = NonNull::new(front).map(Handle);
    let duration = info.duration.time()?;
    let mut video = Self::empty(handle, info, input.clone());
    if panorama {
      let front = Self::empty(
        front.context("missing OSV front lens")?,
        info,
        input.clone(),
      );
      let recording = Arc::new(Recording::from_file(input.file().clone(), duration)?);
      video.pair = Some(Box::new(Pair { front, recording }));
    }
    Ok(video)
  }

  /// An independent sample cursor on the same verified asset. Reuse
  /// track metadata without disturbing either playback position.
  pub(super) fn sibling(&self) -> Option<Self> {
    // SAFETY: The source is alive on its owning worker. A successful
    // call transfers one newly retained source with no active reader.
    let raw = unsafe { rv_source_cursor(self.handle.0.as_ptr()) };
    let mut copy = Self::empty(Handle(NonNull::new(raw)?), self.info, self.input.clone());
    if let Some(pair) = &self.pair {
      copy.pair = Some(Box::new(Pair {
        front: pair.front.sibling()?,
        recording: pair.recording.clone(),
      }));
    }
    Some(copy)
  }

  fn empty(handle: Handle, info: Info, input: Arc<DecoderStream>) -> Self {
    Self {
      handle,
      input,
      info,
      current: None,
      next: None,
      ended: false,
      last: None,
      pair: None,
    }
  }

  pub fn kind(&self) -> Result<MediaKind> {
    let duration = self.info.duration.time()?;
    if self.info.video == 0 {
      return Ok(MediaKind::Audio { duration });
    }
    if let Some(pair) = &self.pair {
      return Ok(MediaKind::Panorama {
        eye_size: self.info.width,
        water: None,
        tracking: None,
        readout: None,
        frame_duration: pair.recording.frame_duration(),
        duration,
        has_audio: self.info.audio == 1,
      });
    }
    Ok(MediaKind::Video {
      size: Size {
        width: self.info.width,
        height: self.info.height,
      },
      duration,
      has_audio: self.info.audio == 1,
    })
  }

  fn decode(&mut self, _through: Time, stats: &mut Option<ReaderCost>) -> Result<Option<Decoded>> {
    #[cfg(windows)]
    let through = Stamp::seek_hint(_through)?;
    let mut pts = Stamp::default();
    let mut raw = ptr::null_mut();
    let mut message = [0; 512];
    // SAFETY: This reader is single-owner, all output slots are writable,
    // and the native helper retains a returned buffer before releasing its sample.
    let result = timed(stats.as_mut().map(|s| &mut s.read_us), || unsafe {
      rv_next(
        self.handle.0.as_ptr(),
        #[cfg(windows)]
        through,
        &mut pts,
        &mut raw,
        message.as_mut_ptr(),
      )
    });
    if result == 0 {
      return Ok(None);
    }
    if result < 0 {
      return Err(failure(&message));
    }
    let ptr = NonNull::new(raw).context("video frame is missing")?;
    #[cfg(target_os = "macos")]
    let pixels = Buffer(unsafe { CFRetained::from_raw(ptr) });
    #[cfg(windows)]
    let pixels = Buffer(Handle(ptr));
    if let Some(cost) = stats {
      cost.decoded += result as u32;
    }
    Ok(Some(Decoded {
      at: pts.time()?,
      pixels,
    }))
  }

  fn seek(&mut self, start: Time, stats: &mut Option<ReaderCost>) -> Result<()> {
    self.current = None;
    self.next = None;
    self.ended = false;
    self.last = None;
    let mut message = [0; 512];
    let hint = Stamp::seek_hint(start)?;
    if let Some(cost) = stats {
      cost.seeks += 1;
    }
    // SAFETY: The handle is live, the timestamp fits CMTime, and the native
    // helper has a fixed 512-byte error buffer.
    if timed(stats.as_mut().map(|s| &mut s.seek_us), || unsafe {
      rv_seek(
        self.handle.0.as_ptr(),
        hint,
        if self.info.matrix != 0 {
          self.info.pixel_format
        } else {
          crate::surface::BGRA
        },
        message.as_mut_ptr(),
      )
    }) == 0
    {
      return Err(failure(&message));
    }
    self.current = self.decode(Time::ZERO, stats)?;
    Ok(())
  }

  /// True only when sampling this time needs no movement, including
  /// several off-grid requests inside one already decoded hold.
  pub(crate) fn selected_contains(&self, at: Time) -> bool {
    self.current.as_ref().is_some_and(|f| f.at <= at)
      && self
        .last
        .is_some_and(|t| at <= t || self.ended || self.next.as_ref().is_some_and(|f| at < f.at))
  }

  /// A nearby forward request can keep the existing presentation cursor.
  /// A request inside an already decoded hold is also a cache hit.
  pub(crate) fn can_continue(&self, at: Time) -> bool {
    self.selected_contains(at)
      || self.current.as_ref().is_some_and(|c| c.at <= at)
        && self
          .last
          .is_some_and(|last| at.as_seconds() - last.as_seconds() <= 0.5)
  }

  pub(crate) fn prime(&mut self, at: Time) -> Result<()> {
    self.check_time(at)?;
    self.select(at, &mut None)?;
    if let Some(pair) = &mut self.pair {
      pair.front.select(at, &mut None)?;
    }
    Ok(())
  }

  pub fn frame(&mut self, gpu: &Gpu, at: Time) -> Result<Input> {
    self.measured_frame(gpu, at, &mut None)
  }

  pub(crate) fn measured_frame(
    &mut self,
    gpu: &Gpu,
    at: Time,
    stats: &mut Option<ReaderCost>,
  ) -> Result<Input> {
    self.frame_with_readout(gpu, at, None, stats)
  }

  pub(crate) fn frame_with_readout(
    &mut self,
    gpu: &Gpu,
    at: Time,
    timing: Option<review_core::PanoramaReadout>,
    stats: &mut Option<ReaderCost>,
  ) -> Result<Input> {
    self.check_time(at)?;
    let rear = self.single_frame(gpu, at, stats)?;
    let Some(pair) = &mut self.pair else {
      return Ok(rear);
    };
    let front = pair.front.single_frame(gpu, at, stats)?;
    let pts = self.current.as_ref().context("missing OSV rear lens")?.at;
    ensure!(
      pair.front.selected_time() == Some(pts),
      "OSV lens timestamps disagree"
    );
    let capture = pair.recording.capture(pts)?;
    let rows = timing.map(|t| pair.recording.readout(pts, t)).transpose()?;
    Input::dual_fisheye_with_readout(rear, front, capture, rows)
  }

  fn single_frame(&mut self, gpu: &Gpu, at: Time, stats: &mut Option<ReaderCost>) -> Result<Input> {
    match self.read_frame(gpu, at, stats) {
      Err(_) if self.info.matrix != 0 => {
        // A platform decoder may reject the two-plane format or omit a
        // bindable surface. Retry the exact time once on the RGB path.
        self.info.matrix = 0;
        self.last = None;
        if let Some(cost) = stats {
          cost.fallbacks += 1;
        }
        self.read_frame(gpu, at, stats)
      }
      other => other,
    }
  }

  fn check_time(&self, at: Time) -> Result<()> {
    ensure!(self.info.video != 0, "the asset has no video");
    ensure!(
      at < self.info.duration.time()?,
      "time outside video duration"
    );
    Ok(())
  }

  fn read_frame(&mut self, gpu: &Gpu, at: Time, stats: &mut Option<ReaderCost>) -> Result<Input> {
    self.select(at, stats)?;
    let current = self.current.as_ref().context("no selected frame")?;
    #[cfg(windows)]
    let (import, upload) = match stats {
      Some(reader) => (Some(&mut reader.import_us), Some(&mut reader.upload)),
      None => (None, None),
    };
    #[cfg(target_os = "macos")]
    let import = stats.as_mut().map(|s| &mut s.import_us);
    let input = timed(import, || {
      current.pixels.sampled_video(
        gpu,
        self.info.matrix,
        #[cfg(windows)]
        upload,
      )
    })?;
    Ok(input.oriented(self.info.transform.map(|x| x as f32)))
  }

  fn select(&mut self, at: Time, stats: &mut Option<ReaderCost>) -> Result<()> {
    if !self.can_continue(at) {
      self.seek(at, stats)?;
      // Unindexed material can have a hold longer than its initial preroll.
      // Widen the search without assuming a particular recording frame rate.
      let mut back = Time::seconds(1);
      while self.current.as_ref().is_none_or(|c| c.at > at) && at > Time::ZERO {
        let start = at.minus(back).unwrap_or_default();
        self.seek(start, stats)?;
        if start == Time::ZERO {
          break;
        }
        back = back.times(2).unwrap_or(at);
      }
    }
    // Exact requests need just their own sample. For off-grid requests keep
    // the first newer sample for the next frame without presenting it early.
    while self.current.as_ref().is_some_and(|c| c.at < at) && !self.ended {
      if self.next.is_none() {
        self.next = self.decode(at, stats)?;
        self.ended = self.next.is_none();
      }
      if self.next.as_ref().is_none_or(|n| n.at > at) {
        break;
      }
      self.current = self.next.take();
    }
    let current = self.current.as_ref().context("no decodable frame")?;
    ensure!(current.at <= at, "before the first video sample");
    self.last = Some(at);
    Ok(())
  }

  pub(crate) fn selected_bytes(&self) -> u64 {
    self.current.as_ref().map_or(0, |f| f.pixels.bytes())
      + self.pair.as_ref().map_or(0, |p| p.front.selected_bytes())
  }

  pub(crate) fn retained_bytes(&self) -> u64 {
    self
      .current
      .iter()
      .chain(&self.next)
      .map(|f| f.pixels.bytes())
      .sum::<u64>()
      + self.pair.as_ref().map_or(0, |p| p.front.retained_bytes())
  }

  pub fn proxy_eligible(&self) -> bool {
    self.info.proxy_eligible != 0
  }

  /// Advance the decoder by at most one sample. A preview copy uses
  /// every actual presentation timestamp, including variable cadence.
  pub(crate) fn next_sample_time(&mut self) -> Result<Option<Time>> {
    let at = self.selected_time().context("no selected video sample")?;
    if self.next.is_none() && !self.ended {
      self.next = self.decode(Time::ZERO, &mut None)?;
      self.ended = self.next.is_none();
    }
    ensure!(
      self.next.as_ref().is_none_or(|n| n.at > at),
      "video samples out of order"
    );
    Ok(self.next.as_ref().map(|f| f.at))
  }

  pub fn selected_time(&self) -> Option<Time> {
    self.current.as_ref().map(|s| s.at)
  }

  pub fn frame_times(&self) -> Option<FrameTimes> {
    self.frame_times_at(self.selected_time()?)
  }

  pub(crate) fn frame_times_at(&self, current: Time) -> Option<FrameTimes> {
    let mut previous = Stamp::default();
    let mut next = Stamp::default();
    let mut step = Stamp::default();
    // SAFETY: The single-owner source remains live, the cursor is local to
    // this call and the output timestamps are initialized and writable.
    let result = unsafe {
      rv_neighbors(
        self.handle.0.as_ptr(),
        current.try_into().ok()?,
        &mut previous,
        &mut next,
        &mut step,
      )
    };
    (result == 1).then(|| FrameTimes {
      current,
      previous: previous.time().ok().filter(|t| *t < current),
      next: next.time().ok().filter(|t| *t > current),
      cadence: step
        .time()
        .ok()
        .filter(|t| (1. / 240.0..=1.).contains(&t.as_seconds())),
    })
  }

  /// Interleaved stereo at the mix clock. Read at most ten seconds per request.
  pub fn audio(&mut self, start: u64, frames: u32) -> Result<Vec<[f32; 2]>> {
    ensure!(
      frames <= 480_000 && start <= i64::MAX as u64 - u64::from(frames),
      "invalid PCM range"
    );
    let mut data = vec![[0.; 2]; frames as usize];
    if frames == 0 {
      return Ok(data);
    }
    let mut message = [0; 512];
    // SAFETY: data has exactly two writable floats per requested frame.
    // The reader copies the requested range synchronously and retains no pointers.
    if unsafe {
      rv_read_audio(
        self.handle.0.as_ptr(),
        start as i64,
        frames,
        data.as_mut_ptr().cast(),
        message.as_mut_ptr(),
      )
    } == 0
    {
      return Err(failure(&message));
    }
    Ok(data)
  }
}

#[cfg(test)]
mod tests;
