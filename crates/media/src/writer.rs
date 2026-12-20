use crate::{
  native::{Handle, Stamp, failure, path_bytes},
  surface::Buffer,
};
use anyhow::{Result, ensure};
use objc2_core_video::CVPixelBuffer;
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
    sound: i32,
    hardware: i32,
    message: *mut u8,
  ) -> *mut c_void;
  fn rv_write_frame(
    writer: *mut c_void,
    buffer: *const CVPixelBuffer,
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

pub(crate) struct Writer(Handle);

impl Writer {
  pub fn new(path: &Path, size: Size, step: Time, sound: bool, hardware: bool) -> Result<Self> {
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
    let mut message = [0; 512];
    // SAFETY: The URL source is NUL terminated and all outputs match the
    // native function. An owned writer is retained until finish or drop.
    let raw = unsafe {
      rv_writer_open(
        path.as_ptr(),
        size.width,
        size.height,
        step.try_into()?,
        sound.into(),
        hardware.into(),
        message.as_mut_ptr(),
      )
    };
    Ok(Self(Handle(
      NonNull::new(raw).ok_or_else(|| failure(&message))?,
    )))
  }

  pub fn next(&self, video: bool, audio: bool, prefer_audio: bool) -> Result<Stream> {
    let mut message = [0; 512];
    // SAFETY: Only the export worker owns this handle. The stream flags
    // indicate which inputs are still open and the error slot is writable.
    match unsafe {
      rv_writer_next(
        self.0.0.as_ptr(),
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
    let mut message = [0; 512];
    // SAFETY: Core Video retains the completed frame for the encoder.
    if unsafe {
      rv_write_frame(
        self.0.0.as_ptr(),
        &*buffer.0,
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
        self.0.0.as_ptr(),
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

  pub fn finish(self, end: Time) -> Result<()> {
    let mut message = [0; 512];
    // SAFETY: This consumes the writer. Its handle lives through finalization.
    if unsafe { rv_writer_finish(self.0.0.as_ptr(), end.try_into()?, message.as_mut_ptr()) } == 0 {
      return Err(failure(&message));
    }
    Ok(())
  }
}
