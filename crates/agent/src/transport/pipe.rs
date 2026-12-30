//! One user-only, local Windows named pipe per canonical control path.
//! No rendezvous file, network port or reusable authentication secret.
use crate::windows;
use sha2::{Digest, Sha256};
use std::{
  fs::{self, File},
  io::{self, Read, Write},
  os::windows::{
    fs::OpenOptionsExt,
    io::{AsRawHandle, FromRawHandle},
  },
  path::{Path, PathBuf},
  ptr::{null, null_mut},
  sync::Mutex,
  time::{Duration, Instant},
};
use windows_sys::Win32::{
  Foundation::*, Security::Authorization::SE_KERNEL_OBJECT, Storage::FileSystem::*,
  System::Pipes::*,
};

fn name(path: &Path) -> io::Result<String> {
  let dir = path
    .parent()
    .filter(|p| !p.as_os_str().is_empty())
    .unwrap_or(Path::new("."));
  let file = path
    .file_name()
    .ok_or_else(|| io::Error::other("Missing control name"))?;
  let resolved = dir.canonicalize()?.join(file);
  let key = resolved
    .to_str()
    .ok_or_else(|| io::Error::other("Invalid control path"))?
    .to_lowercase();
  let hash = Sha256::digest(key.as_bytes());
  Ok(format!(
    r"\\.\pipe\clip-review-v2-{:x}",
    u128::from_le_bytes(hash[..16].try_into().unwrap())
  ))
}

pub struct InstalledEndpoint {
  path: PathBuf,
  _lock: File,
}

impl InstalledEndpoint {
  fn reserve(dir: &Path) -> io::Result<Option<File>> {
    windows::create_private_dir(dir)?;
    let lock = windows::lock_file(&dir.join("viewer.lock"))?;
    match lock.try_lock() {
      Ok(()) => Ok(Some(lock)),
      Err(fs::TryLockError::WouldBlock) => Ok(None),
      Err(fs::TryLockError::Error(e)) => Err(e),
    }
  }

  pub fn available(dir: &Path) -> io::Result<bool> {
    Ok(Self::reserve(dir)?.is_some())
  }

  pub fn claim(dir: &Path) -> io::Result<Self> {
    let lock =
      Self::reserve(dir)?.ok_or_else(|| io::Error::other("The installed viewer is running"))?;
    Ok(Self {
      path: dir.join("review.sock"),
      _lock: lock,
    })
  }

  pub fn path(&self) -> &Path {
    &self.path
  }
}

pub(super) struct BoundSocket;
pub(super) struct Listener {
  name: Vec<u16>,
  waiting: Mutex<File>,
}
pub(super) struct Stream(File);

fn instance(name: &[u16], first: bool) -> io::Result<File> {
  windows::security(|attrs| {
    let flags = PIPE_ACCESS_DUPLEX
      | if first {
        FILE_FLAG_FIRST_PIPE_INSTANCE
      } else {
        0
      };
    // SAFETY: name is terminated and the caller keeps the private
    // descriptor alive. A successful handle transfers to File exactly once.
    let raw = unsafe {
      CreateNamedPipeW(
        name.as_ptr(),
        flags,
        PIPE_TYPE_BYTE | PIPE_NOWAIT | PIPE_REJECT_REMOTE_CLIENTS,
        8,
        65536,
        65536,
        1000,
        attrs,
      )
    };
    if raw == INVALID_HANDLE_VALUE {
      return Err(io::Error::last_os_error());
    }
    Ok(unsafe { File::from_raw_handle(raw) })
  })
}

impl BoundSocket {
  pub(super) fn bind(path: &Path) -> io::Result<(Self, Listener)> {
    let name = name(path)?.encode_utf16().chain([0]).collect::<Vec<_>>();
    let waiting = Mutex::new(instance(&name, true)?);
    Ok((Self, Listener { name, waiting }))
  }
}

impl Listener {
  pub(super) fn accept(&self) -> io::Result<(Stream, ())> {
    let mut slot = self
      .waiting
      .lock()
      .map_err(|_| io::Error::other("Control listener stopped"))?;
    // SAFETY: Each pipe is synchronous and nonblocking. The lock keeps
    // the current instance alive while it accepts exactly one client.
    if unsafe { ConnectNamedPipe(slot.as_raw_handle(), null_mut()) } == 0 {
      let error = io::Error::last_os_error();
      match error.raw_os_error().map(|n| n as u32) {
        Some(ERROR_PIPE_LISTENING) => return Err(io::ErrorKind::WouldBlock.into()),
        Some(ERROR_PIPE_CONNECTED) => (),
        Some(ERROR_NO_DATA) => {
          *slot = instance(&self.name, false)?;
          return Err(io::ErrorKind::WouldBlock.into());
        }
        _ => return Err(error),
      }
    }
    let next = instance(&self.name, false)?;
    Ok((Stream(std::mem::replace(&mut *slot, next)), ()))
  }
}

pub(super) fn connect(path: &Path) -> io::Result<Stream> {
  let name = name(path)?;
  let deadline = Instant::now() + Duration::from_secs(2);
  let file = loop {
    match File::options()
      .read(true)
      .write(true)
      .custom_flags(SECURITY_SQOS_PRESENT | SECURITY_IDENTIFICATION)
      .open(&name)
    {
      Err(e) if e.raw_os_error() == Some(ERROR_PIPE_BUSY as i32) && Instant::now() < deadline => {
        std::thread::sleep(Duration::from_millis(5))
      }
      result => break result?,
    }
  };
  windows::private(file.as_raw_handle(), SE_KERNEL_OBJECT)?;
  let mode = PIPE_READMODE_BYTE | PIPE_NOWAIT;
  // SAFETY: This client owns its handle and only changes the read mode.
  if unsafe { SetNamedPipeHandleState(file.as_raw_handle(), &mode, null(), null()) } == 0 {
    return Err(io::Error::last_os_error());
  }
  Ok(Stream(file))
}

impl Read for Stream {
  fn read(&mut self, bytes: &mut [u8]) -> io::Result<usize> {
    // Some Win32 pipe reads report an empty nonblocking queue as a
    // zero-byte read. Peek distinguishes an idle peer from a closed one.
    let mut available = 0;
    // SAFETY: The pipe is live, only the count is requested and this
    // stream has a single reader.
    if unsafe {
      PeekNamedPipe(
        self.0.as_raw_handle(),
        null_mut(),
        0,
        null_mut(),
        &mut available,
        null_mut(),
      )
    } == 0
    {
      return Err(io::Error::last_os_error());
    }
    if available == 0 {
      return Err(io::ErrorKind::WouldBlock.into());
    }
    let count = bytes.len().min(available as usize);
    self.0.read(&mut bytes[..count])
  }
}

impl Write for Stream {
  fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
    match self.0.write(&bytes[..bytes.len().min(32768)]) {
      Ok(0) if !bytes.is_empty() => Err(io::ErrorKind::WouldBlock.into()),
      result => result,
    }
  }
  fn flush(&mut self) -> io::Result<()> {
    Ok(())
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn same_user_control_is_exclusive_and_handles_large_messages() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let control = dir.path().join("review control");
    let endpoint = InstalledEndpoint::claim(&control)?;
    assert!(!InstalledEndpoint::available(&control)?);
    let server = crate::transport::Server::bind(endpoint.path(), |bytes| {
      crate::Response::from(Ok(
        serde_json::json!({"size":bytes.len(), "large":"x".repeat(150_000)}),
      ))
    })?;
    assert!(BoundSocket::bind(endpoint.path()).is_err());
    let input = serde_json::to_vec(&"a".repeat(200_000))?;
    let reply = crate::transport::call(endpoint.path(), &input)?;
    assert!(reply.ok);
    drop(server);
    drop(endpoint);
    assert!(InstalledEndpoint::available(&control)?);
    Ok(())
  }
}
