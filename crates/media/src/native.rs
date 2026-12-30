use anyhow::{Context, Result, anyhow, ensure};
use review_core::Time;
use std::{
  ffi::{CString, c_void},
  path::Path,
  ptr::NonNull,
};

#[derive(Copy, Clone, Default)]
#[repr(C)]
pub struct Stamp {
  ticks: i64,
  scale: i32,
}

impl TryFrom<Time> for Stamp {
  type Error = anyhow::Error;
  fn try_from(t: Time) -> Result<Self> {
    Ok(Self {
      ticks: t
        .ticks()
        .try_into()
        .context("timestamp exceeds Core Media's value range")?,
      scale: t
        .scale()
        .try_into()
        .context("timestamp exceeds Core Media's timescale range")?,
    })
  }
}

impl Stamp {
  /// Only the decoder's starting hint may lose precision. Round it down so
  /// a seek cannot skip the requested sample. The presentation cursor still
  /// compares the original rational request with each decoded timestamp.
  pub fn seek_hint(at: Time) -> Result<Self> {
    const SEEK_SCALE: u32 = 1_764_000_000;
    if at.scale() > i32::MAX as u32 {
      return Time::new(at.units_floor(SEEK_SCALE)?, SEEK_SCALE)?.try_into();
    }
    at.try_into()
  }

  pub fn time(self) -> Result<Time> {
    ensure!(self.scale > 0 && self.ticks >= 0, "invalid media timestamp");
    Ok(Time::new(self.ticks as u64, self.scale as u32)?)
  }
}

unsafe extern "C" {
  fn rv_release(object: *mut c_void);
}

pub struct Handle(pub NonNull<c_void>);
impl Drop for Handle {
  fn drop(&mut self) {
    // SAFETY: Only a retained bridge object can construct this private type.
    unsafe { rv_release(self.0.as_ptr()) };
  }
}

pub fn path_bytes(path: &Path) -> Result<CString> {
  #[cfg(unix)]
  {
    use std::os::unix::ffi::OsStrExt;
    Ok(CString::new(path.as_os_str().as_bytes())?)
  }
  #[cfg(windows)]
  {
    Ok(CString::new(
      path.to_str().context("invalid Unicode media path")?,
    )?)
  }
}

pub fn failure(message: &[u8; 512]) -> anyhow::Error {
  let end = message
    .iter()
    .position(|x| *x == 0)
    .unwrap_or(message.len());
  anyhow!("{}", String::from_utf8_lossy(&message[..end]))
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn seek_hints_keep_native_scales_or_round_toward_the_previous_sample() -> Result<()> {
    for at in [
      Time::new(1001, 30_000)?,
      Time::new(1, i32::MAX as u32)?,
      Time::new(1_763_999_999, 3_528_000_000)?,
      Time::new(23_000_000_019, u32::MAX)?,
    ] {
      let hint = Stamp::seek_hint(at)?.time()?;
      assert!(hint <= at);
      if at.scale() <= i32::MAX as u32 {
        assert_eq!(hint, at);
      } else {
        assert!(Stamp::try_from(at).is_err());
        assert!(hint.plus(Time::new(1, 1_764_000_000)?)? > at);
      }
    }
    Ok(())
  }
}
