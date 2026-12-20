//! One JSON request per private local connection. All editing work runs
//! outside the UI thread. A new client only needs a path and the protocol.
#[allow(unsafe_code)]
mod socket;
mod wire;
pub use socket::InstalledEndpoint;

use crate::{Error, MAX_REQUEST, Response};
use std::{
  io,
  os::unix::net::UnixStream,
  path::Path,
  sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
  },
  thread,
  time::{Duration, Instant},
};

pub struct Server {
  stopping: Arc<AtomicBool>,
  _bound: socket::BoundSocket,
}

impl Server {
  pub fn bind(
    path: &Path,
    respond: impl Fn(&[u8]) -> Response + Send + Sync + 'static,
  ) -> io::Result<Self> {
    let (bound, listener) = socket::BoundSocket::bind(path)?;
    let server = Self {
      stopping: Arc::new(AtomicBool::new(false)),
      _bound: bound,
    };
    let respond = Arc::new(respond);
    let listener = Arc::new(listener);
    for _ in 0..3 {
      let stopping = server.stopping.clone();
      let respond = respond.clone();
      let listener = listener.clone();
      thread::Builder::new()
        .name("review agent".into())
        .spawn(move || {
          while !stopping.load(Ordering::Acquire) {
            match listener.accept() {
              Ok((mut stream, _)) => {
                let Ok(command) = receive(&mut stream) else {
                  continue;
                };
                if stopping.load(Ordering::Acquire) {
                  break;
                }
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
    self.stopping.store(true, Ordering::Release);
  }
}

fn receive(stream: &mut UnixStream) -> io::Result<Vec<u8>> {
  socket::check_peer(stream)?;
  stream.set_nonblocking(true)?;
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
