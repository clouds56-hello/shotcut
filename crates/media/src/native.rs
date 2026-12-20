use anyhow::{Result, anyhow, ensure};
use review_core::Time;
use std::{
  ffi::{CString, c_void},
  os::unix::ffi::OsStrExt,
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
      ticks: t.ticks().try_into()?,
      scale: t.scale().try_into()?,
    })
  }
}

impl Stamp {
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
  Ok(CString::new(path.as_os_str().as_bytes())?)
}

pub fn failure(message: &[u8; 512]) -> anyhow::Error {
  let end = message
    .iter()
    .position(|x| *x == 0)
    .unwrap_or(message.len());
  anyhow!("{}", String::from_utf8_lossy(&message[..end]))
}
