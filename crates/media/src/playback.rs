//! A single preview sink owned by the audio worker. Dropping it flushes
//! scheduled buffers, so a seek cannot leak the previous selection.
use crate::native::{Handle, failure};
use anyhow::{Result, ensure};
use std::{ffi::c_void, ptr::NonNull};

unsafe extern "C" {
  fn rv_sound_open(manual: i32, message: *mut u8) -> *mut c_void;
  fn rv_sound_schedule(
    handle: *mut c_void,
    input: *const f32,
    frames: u32,
    message: *mut u8,
  ) -> i32;
  fn rv_sound_reset(handle: *mut c_void, message: *mut u8) -> i32;
  fn rv_sound_position(handle: *mut c_void, start: i32, message: *mut u8) -> i64;
  fn rv_sound_read(handle: *mut c_void, frames: u32, dest: *mut f32, message: *mut u8) -> i32;
}

pub struct Playback(Handle);
impl Playback {
  pub fn open(manual: bool) -> Result<Self> {
    let mut message = [0; 512];
    // SAFETY: The bridge writes at most 512 bytes. On success it transfers
    // one retained object to the caller. It stays on the audio thread.
    let handle = unsafe { rv_sound_open(manual.into(), message.as_mut_ptr()) };
    Ok(Self(Handle(
      NonNull::new(handle).ok_or_else(|| failure(&message))?,
    )))
  }

  pub fn queue(&mut self, pcm: &[[f32; 2]]) -> Result<()> {
    ensure!(
      !pcm.is_empty() && pcm.len() <= 48000,
      "invalid audio buffer length"
    );
    let mut message = [0; 512];
    // SAFETY: Each array is two adjacent floats. The native function
    // copies all samples to the player's own non-interleaved buffers.
    if unsafe {
      rv_sound_schedule(
        self.0.0.as_ptr(),
        pcm.as_ptr().cast(),
        pcm.len() as u32,
        message.as_mut_ptr(),
      )
    } == 0
    {
      return Err(failure(&message));
    }
    Ok(())
  }

  /// Discard the old schedule and begin a new sample clock without
  /// reconnecting the audio device. The player remains stopped.
  pub fn reset(&mut self) -> Result<()> {
    let mut message = [0; 512];
    // SAFETY: The sink has a single owner. No native operation retains the
    // output message or accesses another thread's player.
    if unsafe { rv_sound_reset(self.0.0.as_ptr(), message.as_mut_ptr()) } == 0 {
      return Err(failure(&message));
    }
    Ok(())
  }

  pub fn start(&mut self) -> Result<()> {
    self.clock(true).map(|_| ())
  }
  pub fn position(&self) -> Result<u64> {
    self.clock(false)
  }
  fn clock(&self, start: bool) -> Result<u64> {
    let mut message = [0; 512];
    // SAFETY: This handle remains owned for the whole synchronous call.
    let value = unsafe { rv_sound_position(self.0.0.as_ptr(), start.into(), message.as_mut_ptr()) };
    u64::try_from(value).map_err(|_| failure(&message))
  }

  /// Pull manual output in a hidden test. No speaker access is required.
  pub fn read(&mut self, out: &mut [[f32; 2]]) -> Result<()> {
    ensure!(
      !out.is_empty() && out.len() <= 4096,
      "invalid manual audio request"
    );
    let mut message = [0; 512];
    // SAFETY: A unique slice protects the output while the helper fills
    // exactly the requested count of stereo pairs, or reports failure.
    if unsafe {
      rv_sound_read(
        self.0.0.as_ptr(),
        out.len() as u32,
        out.as_mut_ptr().cast(),
        message.as_mut_ptr(),
      )
    } == 0
    {
      return Err(failure(&message));
    }
    Ok(())
  }
}

#[test]
fn hidden_preview_delivers_scheduled_stereo_and_counts_samples() -> Result<()> {
  let mut sink = Playback::open(true)?;
  let a = (0..6000)
    .map(|n| {
      let x = (n as f32 * 0.017).sin() * 0.2;
      [x, -x * 0.5]
    })
    .collect::<Vec<_>>();
  sink.queue(&a[..3000])?;
  sink.queue(&a[3000..])?;
  sink.start()?;
  let mut out = vec![[0.; 2]; a.len()];
  sink.read(&mut out[..4096])?;
  assert_eq!(sink.position()?, 4096);
  sink.read(&mut out[4096..])?;
  assert_eq!(sink.position()?, 6000);
  for (got, want) in out.iter().flatten().zip(a.iter().flatten()) {
    assert!((got - want).abs() < 0.0001, "{got} vs {want}");
  }
  Ok(())
}

#[test]
fn resetting_the_schedule_preserves_the_device_and_restarts_at_sample_zero() -> Result<()> {
  let mut sink = Playback::open(true)?;
  let mut out = [[0.; 2]; 128];
  for sample in [[0.5, -0.25], [-0.25, 0.75], [0., 0.375]] {
    sink.queue(&[sample; 256])?;
    sink.start()?;
    sink.read(&mut out)?;
    for frame in out {
      assert!((frame[0] - sample[0]).abs() < 0.0001);
      assert!((frame[1] - sample[1]).abs() < 0.0001);
    }
    assert_eq!(sink.position()?, 128);
    sink.reset()?;
    assert_eq!(sink.position()?, 0);
  }
  Ok(())
}
