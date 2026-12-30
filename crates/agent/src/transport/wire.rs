use super::Stream;
#[cfg(target_os = "macos")]
use rustix::event::{PollFd, PollFlags, Timespec, poll};
use std::{
  io::{self, Read, Write},
  time::{Duration, Instant},
};

fn remaining(deadline: Instant) -> io::Result<Duration> {
  deadline
    .checked_duration_since(Instant::now())
    .filter(|d| !d.is_zero())
    .ok_or_else(|| io::Error::new(io::ErrorKind::TimedOut, "Socket operation timed out."))
}

// Poll only when an operation would block. Resetting SO_RCVTIMEO during
// a multi-part response can fail on Darwin even with unread bytes queued.
#[cfg(target_os = "macos")]
fn wait_ready(stream: &Stream, flags: PollFlags, deadline: Instant) -> io::Result<()> {
  let mut fds = [PollFd::new(stream, flags)];
  loop {
    let timeout = Timespec::try_from(remaining(deadline)?).map_err(io::Error::other)?;
    match poll(&mut fds, Some(&timeout)) {
      Err(rustix::io::Errno::INTR) | Ok(0) => continue,
      Err(error) => return Err(error.into()),
      Ok(_) => return Ok(()),
    }
  }
}

pub(super) fn read_message(
  stream: &mut Stream,
  limit: usize,
  deadline: Instant,
) -> io::Result<Vec<u8>> {
  let mut bytes = Vec::new();
  let mut buffer = [0u8; 8192];
  loop {
    remaining(deadline)?;
    let count = match stream.read(&mut buffer) {
      Ok(0) => return Err(io::Error::other("Expected a newline after JSON.")),
      Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
      Err(error) if error.kind() == io::ErrorKind::WouldBlock => {
        #[cfg(target_os = "macos")]
        wait_ready(stream, PollFlags::IN, deadline)?;
        #[cfg(windows)]
        std::thread::sleep(Duration::from_millis(1));
        continue;
      }
      result => result?,
    };
    let chunk = &buffer[..count];
    let end = chunk
      .iter()
      .position(|byte| *byte == b'\n')
      .unwrap_or(count);
    if end > limit - bytes.len() {
      return Err(io::Error::other("Socket message too large."));
    }
    bytes.extend_from_slice(&chunk[..end]);
    if end < count {
      return Ok(bytes);
    }
  }
}

pub(super) fn write_message(
  stream: &mut Stream,
  mut bytes: &[u8],
  deadline: Instant,
) -> io::Result<()> {
  while !bytes.is_empty() {
    remaining(deadline)?;
    match stream.write(bytes) {
      Ok(0) => return Err(io::Error::other("Socket closed while writing JSON.")),
      Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
      Err(error) if error.kind() == io::ErrorKind::WouldBlock => {
        #[cfg(target_os = "macos")]
        wait_ready(stream, PollFlags::OUT, deadline)?;
        #[cfg(windows)]
        std::thread::sleep(Duration::from_millis(1));
      }
      Ok(count) => bytes = &bytes[count..],
      Err(error) => return Err(error),
    }
  }
  Ok(())
}
