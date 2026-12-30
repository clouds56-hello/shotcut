use crate::{
  native::{Handle, Stamp, failure, path_bytes},
  surface::Buffer,
};
use anyhow::{Result, ensure};
#[cfg(target_os = "macos")]
use objc2_core_video::CVPixelBuffer as NativeFrame;
#[cfg(windows)]
type NativeFrame = u8;
use review_core::{Size, Time};
use std::{
  ffi::{c_char, c_void},
  path::Path,
  ptr::NonNull,
};

unsafe extern "C" {
  fn rv_writer_next(
    writer: *mut c_void,
    video: i32,
    audio: i32,
    prefer_audio: i32,
    message: *mut u8,
  ) -> i32;
  fn rv_writer_open(
    path: *const c_char,
    width: u32,
    height: u32,
    step: Stamp,
    movie_scale: i32,
    video_scale: i32,
    sound: i32,
    hardware: i32,
    intra: i32,
    message: *mut u8,
  ) -> *mut c_void;
  fn rv_write_frame(
    writer: *mut c_void,
    buffer: *const NativeFrame,
    at: Stamp,
    message: *mut u8,
  ) -> i32;
  fn rv_write_audio(
    writer: *mut c_void,
    pcm: *const f32,
    count: u32,
    start: i64,
    message: *mut u8,
  ) -> i32;
  fn rv_writer_finish(writer: *mut c_void, end: Stamp, message: *mut u8) -> i32;
}

pub(crate) enum Stream {
  Video,
  Audio,
}

// Movie edits use the presentation clock. Video sample durations use
// the track clock. A clock based only on the frame rate cannot represent
// the duration of an arbitrary last partial frame.
fn common_scale(a: u32, b: u32) -> Option<u32> {
  let (mut x, mut y) = (a, b);
  while y != 0 {
    (x, y) = (y, x % y);
  }
  (a / x)
    .checked_mul(b)
    .filter(|&scale| scale <= i32::MAX as u32)
}

#[derive(Debug, PartialEq, Eq)]
struct Clocks {
  movie: i32,
  video: i32,
}

impl Clocks {
  fn new(step: Time, end: Time, sound: bool) -> Result<Self> {
    let shared = common_scale(step.scale(), end.scale());
    // Some independently valid rates have no common Core Media scale.
    // Prioritize exact sample starts on the track and the exact end in
    // the movie. The edit list can trim the track on the movie clock.
    let video = shared.unwrap_or(step.scale());
    let movie = shared.unwrap_or(end.scale());
    let movie = if sound {
      common_scale(movie, crate::SAMPLE_RATE).unwrap_or(movie)
    } else {
      movie
    };
    Ok(Self {
      movie: movie.try_into()?,
      video: video.try_into()?,
    })
  }
}

pub(crate) struct Writer {
  handle: Handle,
  end: Option<Stamp>,
  #[cfg(windows)]
  frame_bytes: usize,
}

impl Writer {
  pub fn new(
    path: &Path,
    size: Size,
    step: Time,
    duration: Time,
    sound: bool,
    hardware: bool,
  ) -> Result<Self> {
    Self::open(path, size, step, Some(duration), sound, hardware)
  }

  /// Frame indices in a local all-intra movie have a fixed storage
  /// clock. The sample table maps each one to its original PTS.
  pub fn proxy(path: &Path, size: Size, step: Time) -> Result<Self> {
    Self::open(path, size, step, None, false, false)
  }

  fn open(
    path: &Path,
    size: Size,
    step: Time,
    duration: Option<Time>,
    sound: bool,
    hardware: bool,
  ) -> Result<Self> {
    ensure!(
      size.width.is_multiple_of(2) && size.height.is_multiple_of(2),
      "H.264 needs even frame dimensions"
    );
    ensure!(
      size.width >= 16 && size.height >= 16 && size.width <= 8192 && size.height <= 8192,
      "unsupported H.264 dimensions"
    );
    ensure!(
      (1.0..=240.0).contains(&(1. / step.as_seconds())),
      "unsupported frame rate"
    );
    let path = path_bytes(path)?;
    let end = duration.map(Stamp::try_from).transpose()?;
    let clocks = Clocks::new(step, duration.unwrap_or(step), sound)?;
    let mut message = [0; 512];
    // SAFETY: The URL source is NUL terminated and all outputs match the
    // native function. An owned writer is retained until finish or drop.
    let raw = unsafe {
      rv_writer_open(
        path.as_ptr(),
        size.width,
        size.height,
        step.try_into()?,
        clocks.movie,
        clocks.video,
        sound.into(),
        hardware.into(),
        duration.is_none().into(),
        message.as_mut_ptr(),
      )
    };
    Ok(Self {
      handle: Handle(NonNull::new(raw).ok_or_else(|| failure(&message))?),
      end,
      #[cfg(windows)]
      frame_bytes: size.width as usize * size.height as usize * 4,
    })
  }

  pub fn next(&self, video: bool, audio: bool, prefer_audio: bool) -> Result<Stream> {
    let mut message = [0; 512];
    // SAFETY: Only the export worker owns this handle. The stream flags
    // indicate which inputs are still open and the error slot is writable.
    match unsafe {
      rv_writer_next(
        self.handle.0.as_ptr(),
        video.into(),
        audio.into(),
        prefer_audio.into(),
        message.as_mut_ptr(),
      )
    } {
      1 => Ok(Stream::Video),
      2 => Ok(Stream::Audio),
      _ => Err(failure(&message)),
    }
  }

  pub fn frame(&mut self, buffer: &Buffer, at: Time) -> Result<()> {
    #[cfg(windows)]
    ensure!(
      buffer.0.len() == self.frame_bytes,
      "incorrect movie frame size"
    );
    let mut message = [0; 512];
    // SAFETY: Core Video retains the completed frame. The Windows
    // encoder consumes the supplied BGRA bytes before returning.
    if unsafe {
      rv_write_frame(
        self.handle.0.as_ptr(),
        #[cfg(target_os = "macos")]
        &*buffer.0,
        #[cfg(windows)]
        buffer.0.as_ptr(),
        at.try_into()?,
        message.as_mut_ptr(),
      )
    } == 0
    {
      return Err(failure(&message));
    }
    Ok(())
  }

  pub fn audio(&mut self, offset: u64, samples: &[[f32; 2]]) -> Result<()> {
    if samples.is_empty() {
      return Ok(());
    }
    let mut message = [0; 512];
    // SAFETY: Each array holds two adjacent floats. The native function
    // copies the entire slice synchronously into an owned sample buffer.
    if unsafe {
      rv_write_audio(
        self.handle.0.as_ptr(),
        samples.as_ptr().cast(),
        samples.len().try_into()?,
        offset.try_into()?,
        message.as_mut_ptr(),
      )
    } == 0
    {
      return Err(failure(&message));
    }
    Ok(())
  }

  pub fn finish_proxy(mut self, duration: Time) -> Result<()> {
    ensure!(self.end.is_none(), "delivery end already fixed");
    self.end = Some(duration.try_into()?);
    self.finish()
  }

  pub fn finish(self) -> Result<()> {
    let end = self
      .end
      .ok_or_else(|| anyhow::anyhow!("missing movie end"))?;
    let mut message = [0; 512];
    // SAFETY: This consumes the writer. Its handle lives through finalization.
    if unsafe { rv_writer_finish(self.handle.0.as_ptr(), end, message.as_mut_ptr()) } == 0 {
      return Err(failure(&message));
    }
    Ok(())
  }
}

#[cfg(test)]
mod tests {
  use super::*;
  #[test]
  fn film_clock_preserves_the_frame_grid_and_end() -> Result<()> {
    let step = Time::new(1001, 30000)?;
    for sound in [false, true] {
      let clocks = Clocks::new(step, step.times(120)?, sound)?;
      assert_eq!(clocks.video, 30000);
      assert_eq!(clocks.movie % 30000, 0);
      if sound {
        assert_eq!(clocks.movie % 48000, 0);
      }
    }
    let partial = Clocks::new(Time::new(1, 24)?, Time::millis(1001), false)?;
    assert_eq!(partial.video, 3000);
    assert_eq!(partial.movie, 3000);
    let large = Time::new(123_456_789, 2_000_000_009)?;
    let custom = Clocks::new(step, large, true)?;
    assert_eq!(custom.video, 30000);
    assert_eq!(custom.movie, large.scale() as i32);
    assert!(Clocks::new(step, Time::new(1, u32::MAX)?, false).is_err());
    Ok(())
  }
}
