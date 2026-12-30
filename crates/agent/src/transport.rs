//! One JSON request per private local connection. All editing work runs
//! outside the UI thread. A new client only needs a path and the protocol.
mod imports;
#[allow(unsafe_code)]
#[cfg_attr(windows, path = "transport/pipe.rs")]
mod socket;
#[cfg(windows)]
use socket::Stream;
#[cfg(target_os = "macos")]
use std::os::unix::net::UnixStream as Stream;
mod wire;
pub use imports::run;
pub use socket::InstalledEndpoint;

use crate::{Error, MAX_REQUEST, Response};
use std::{
  io,
  path::Path,
  sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
  },
  thread,
  time::{Duration, Instant},
};

/// The owner can stop accepting requests inside its final handler. Keep
/// that response in flight until the client can read it. Other handlers
/// (including long edits) must have finished before the handoff begins.
#[derive(Default)]
struct Activity {
  stopping: AtomicBool,
  running: std::sync::Mutex<usize>,
}

impl Activity {
  fn enter(&self) -> Option<RequestLease<'_>> {
    let mut running = self.running.lock().ok()?;
    if self.stopping.load(Ordering::Acquire) {
      return None;
    }
    *running += 1;
    Some(RequestLease(self))
  }
}

struct RequestLease<'a>(&'a Activity);

impl Drop for RequestLease<'_> {
  fn drop(&mut self) {
    *self.0.running.lock().unwrap_or_else(|e| e.into_inner()) -= 1;
  }
}

pub struct Server {
  activity: Arc<Activity>,
  _bound: socket::BoundSocket,
}

impl Server {
  /// Call only from a handler that will return the last response. If a
  /// different request is still running, return None without preparing.
  /// An unsuccessful preparation leaves the server available for retry.
  pub fn finish_request<T, E>(
    &self,
    prepare: impl FnOnce() -> Result<T, E>,
  ) -> Result<Option<T>, E> {
    let Ok(running) = self.activity.running.try_lock() else {
      return Ok(None);
    };
    if *running != 1 || self.activity.stopping.load(Ordering::Acquire) {
      return Ok(None);
    }
    let reply = prepare()?;
    self.activity.stopping.store(true, Ordering::Release);
    Ok(Some(reply))
  }

  /// The final response has been written or its peer has disconnected.
  pub fn drained(&self) -> bool {
    self.activity.stopping.load(Ordering::Acquire)
      && self
        .activity
        .running
        .try_lock()
        .is_ok_and(|count| *count == 0)
  }

  pub fn bind(
    path: &Path,
    respond: impl Fn(&[u8]) -> Response + Send + Sync + 'static,
  ) -> io::Result<Self> {
    let (bound, listener) = socket::BoundSocket::bind(path)?;
    let server = Self {
      activity: Arc::default(),
      _bound: bound,
    };
    let respond = Arc::new(respond);
    let listener = Arc::new(listener);
    for _ in 0..3 {
      let activity = server.activity.clone();
      let respond = respond.clone();
      let listener = listener.clone();
      thread::Builder::new()
        .name("review agent".into())
        .spawn(move || {
          while !activity.stopping.load(Ordering::Acquire) {
            match listener.accept() {
              Ok((mut stream, _)) => {
                let Ok(command) = receive(&mut stream) else {
                  continue;
                };
                let Some(_lease) = activity.enter() else {
                  break;
                };
                let response = respond(&command);
                if let Ok(mut data) = serde_json::to_vec(&response) {
                  data.push(b'\n');
                  let _ = wire::write_message(
                    &mut stream,
                    &data,
                    Instant::now() + Duration::from_secs(5),
                  );
                }
              }
              Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
              Err(e) if e.kind() == io::ErrorKind::WouldBlock => {
                thread::sleep(Duration::from_millis(8))
              }
              Err(_) => thread::sleep(Duration::from_millis(20)),
            }
          }
        })?;
    }
    Ok(server)
  }
}

impl Drop for Server {
  fn drop(&mut self) {
    self.activity.stopping.store(true, Ordering::Release);
  }
}

fn receive(stream: &mut Stream) -> io::Result<Vec<u8>> {
  #[cfg(target_os = "macos")]
  {
    socket::check_peer(stream)?;
    stream.set_nonblocking(true)?;
  }
  wire::read_message(stream, MAX_REQUEST, Instant::now() + Duration::from_secs(2))
}

pub fn call(path: &Path, request: &[u8]) -> io::Result<Response> {
  if request.len() > MAX_REQUEST {
    return Ok(Response::from(Err(Error::TooLarge)));
  }
  // Preserve duplicate keys so the typed server decoder can reject them.
  if let Err(e) = serde_json::from_slice::<serde::de::IgnoredAny>(request) {
    return Ok(Response::from(Err(Error::Request(e))));
  }
  let mut line = request.to_vec();
  for b in &mut line {
    if *b == b'\n' {
      *b = b' '
    }
  }
  line.push(b'\n');
  let mut stream = socket::connect(path)?;
  let deadline = Instant::now() + Duration::from_secs(15);
  wire::write_message(&mut stream, &line, deadline)?;
  let response = wire::read_message(&mut stream, 64 * 1024 * 1024, deadline)?;
  Ok(serde_json::from_slice(&response)?)
}
