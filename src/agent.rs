//! One request and one response per local connection. All socket I/O and
//! JSON encoding run off the viewer thread.

mod socket;
#[cfg(test)]
mod tests;

use rustix::event::{PollFd, PollFlags, Timespec, poll};
use serde_json::{Value, json};
use std::{
  ffi::{OsStr, OsString},
  io::{self, Read, Write},
  os::unix::net::UnixStream,
  path::Path,
  process::ExitCode,
  sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
    mpsc::{self, Receiver, SyncSender},
  },
  thread,
  time::{Duration, Instant},
};

const MAX_COMMAND: usize = 1024 * 1024;
// A frame import and a long poll can coexist with interactive commands.
// The viewer accepts only one of each at a time.
const WORKERS: usize = 3;
const READ_TIMEOUT: Duration = Duration::from_secs(2);
const REPLY_TIMEOUT: Duration = Duration::from_secs(5);
const WRITE_TIMEOUT: Duration = Duration::from_secs(5);
const CLIENT_TIMEOUT: Duration = Duration::from_secs(15);
const FRAME_TIMEOUT: Duration = Duration::from_secs(15 * 60);
const TOO_LARGE: &str = "Commands must fit in 1 MiB.";
const USAGE: &str = "Usage: clip-review agent --socket PATH [JSON]";

pub(crate) struct Request {
  pub command: Value,
  expires: Instant,
  reply: SyncSender<Reply>,
}

enum Reply {
  ImportStarted,
  Complete(Value),
}

impl Request {
  pub(crate) fn begin_frame_import(&self) -> Option<Instant> {
    if Instant::now() >= self.expires {
      return None;
    }
    self.reply.try_send(Reply::ImportStarted).ok()?;
    Some(Instant::now() + FRAME_TIMEOUT)
  }

  pub(crate) fn respond(self, response: Value) {
    let _ = self.reply.try_send(Reply::Complete(response));
  }
}

pub(crate) struct Server {
  requests: Receiver<Request>,
  stopping: Arc<AtomicBool>,
  _socket: socket::BoundSocket,
}

impl Server {
  pub(crate) fn bind(path: &Path) -> Result<Self, String> {
    let (socket, listener) = socket::BoundSocket::bind(path).map_err(|e| e.to_string())?;
    let listener = Arc::new(listener);
    let (sender, requests) = mpsc::sync_channel(WORKERS);
    let server = Self {
      requests,
      stopping: Arc::new(AtomicBool::new(false)),
      _socket: socket,
    };
    // A stalled client occupies at most one worker. No tasks or unbounded
    // queues are allocated for connections waiting in the listen backlog.
    for _ in 0..WORKERS {
      let listener = listener.clone();
      let sender = sender.clone();
      let stopping = server.stopping.clone();
      thread::Builder::new()
        .name("agent socket".into())
        .spawn(move || {
          while !stopping.load(Ordering::Relaxed) {
            match listener.accept() {
              Ok((mut stream, _)) => serve(&mut stream, &sender),
              Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
              Err(_) => thread::sleep(Duration::from_millis(20)),
            }
          }
        })
        .map_err(|e| e.to_string())?;
    }
    Ok(server)
  }

  pub(crate) fn try_recv(&self) -> Option<Request> {
    // A delayed viewer tick must not apply an edit after its caller timed out.
    self
      .requests
      .try_iter()
      .find(|request| Instant::now() < request.expires)
  }
}

impl Drop for Server {
  fn drop(&mut self) {
    // Closing a window never waits on a slow reader. The socket name is
    // released synchronously and the detached workers exit on their deadlines.
    self.stopping.store(true, Ordering::Relaxed);
  }
}

fn serve(stream: &mut UnixStream, sender: &SyncSender<Request>) {
  if socket::check_peer(stream).is_err() || stream.set_nonblocking(true).is_err() {
    return;
  }
  let response = read_message(stream, MAX_COMMAND, Instant::now() + READ_TIMEOUT)
    .and_then(|command| dispatch(sender, command, REPLY_TIMEOUT))
    .unwrap_or_else(failure);
  if let Ok(bytes) = encode(&response) {
    let _ = write_message(stream, &bytes, Instant::now() + WRITE_TIMEOUT);
  }
}

// A lost reply says nothing about the job. Suggest only a read, preserving
// a known job ID without echoing output names or other request fields.
fn render_inquiry(command: &Value) -> Option<Value> {
  if command["op"] != "render" {
    return None;
  }
  let mut status = json!({"op":"render","action":"status"});
  match command["action"].as_str()? {
    "status" | "cancel" => {
      if let Some(id) = command.get("id").filter(|id| !id.is_null()) {
        status["id"] = json!(id.as_u64()?);
      }
    }
    "frame" | "range" | "export" => (),
    _ => return None,
  }
  Some(status)
}

pub(crate) fn imports_frames(command: &Value) -> bool {
  command["op"] == "scene" && command["action"] == "import_frames"
}

fn dispatch(sender: &SyncSender<Request>, command: Value, timeout: Duration) -> io::Result<Value> {
  // The importer can finish before the socket consumes its acknowledgement.
  let (reply, response) = mpsc::sync_channel(2);
  let inquiry = render_inquiry(&command);
  // Only the reply to an import can be slow. Keep the short deadline for
  // accepting a queued command, including one addressed to a specific tab.
  let frames = imports_frames(&command);
  let expires = Instant::now() + timeout;
  sender
    .try_send(Request {
      command,
      expires,
      reply,
    })
    .map_err(|_| io::Error::other("The viewer is busy or closing."))?;
  let answer = match response.recv_timeout(expires.saturating_duration_since(Instant::now())) {
    Ok(Reply::ImportStarted) if frames => response.recv_timeout(FRAME_TIMEOUT),
    other => other,
  };
  match answer {
    Ok(Reply::Complete(value)) => Ok(value),
    Ok(Reply::ImportStarted) => Err(io::Error::other("Unexpected import acknowledgement.")),
    Err(mpsc::RecvTimeoutError::Disconnected) => {
      Err(io::Error::other("The viewer closed the request."))
    }
    Err(mpsc::RecvTimeoutError::Timeout) if frames => Err(io::Error::other(
      "PNG import timed out. Check frame_import in state. The import does not edit the timeline.",
    )),
    Err(mpsc::RecvTimeoutError::Timeout) => match inquiry {
      Some(status) => Ok(json!({
        "ok":false,"code":"viewer_timeout",
        "error":"Viewer timed out. Render state is unknown. Check the current job before submitting another render.",
        "status_request":status
      })),
      None => Err(io::Error::other(
        "Viewer timed out. Check the edit before retrying.",
      )),
    },
  }
}

fn failure(error: io::Error) -> Value {
  json!({"ok": false, "error": error.to_string()})
}

fn remaining(deadline: Instant) -> io::Result<Duration> {
  deadline
    .checked_duration_since(Instant::now())
    .filter(|d| !d.is_zero())
    .ok_or_else(|| io::Error::new(io::ErrorKind::TimedOut, "Socket operation timed out."))
}

fn parse(bytes: &[u8]) -> io::Result<Value> {
  serde_json::from_slice(bytes).map_err(|_| io::Error::other("Expected a single JSON value."))
}

fn encode(value: &Value) -> io::Result<Vec<u8>> {
  let mut bytes = serde_json::to_vec(value)?;
  bytes.push(b'\n');
  Ok(bytes)
}

// Poll only when an operation would block. Resetting SO_RCVTIMEO during
// a multi-part response can fail on Darwin even with unread bytes queued.
fn wait_ready(stream: &UnixStream, flags: PollFlags, deadline: Instant) -> io::Result<()> {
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

fn read_message(stream: &mut UnixStream, limit: usize, deadline: Instant) -> io::Result<Value> {
  let mut bytes = Vec::new();
  let mut buffer = [0u8; 8192];
  loop {
    remaining(deadline)?;
    let count = match stream.read(&mut buffer) {
      Ok(0) => return Err(io::Error::other("Expected a newline after JSON.")),
      Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
      Err(error) if error.kind() == io::ErrorKind::WouldBlock => {
        wait_ready(stream, PollFlags::IN, deadline)?;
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
      return Err(io::Error::other(TOO_LARGE));
    }
    bytes.extend_from_slice(&chunk[..end]);
    if end < count {
      return parse(&bytes);
    }
  }
}

fn write_message(stream: &mut UnixStream, mut bytes: &[u8], deadline: Instant) -> io::Result<()> {
  while !bytes.is_empty() {
    remaining(deadline)?;
    match stream.write(bytes) {
      Ok(0) => return Err(io::Error::other("Socket closed while writing JSON.")),
      Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
      Err(error) if error.kind() == io::ErrorKind::WouldBlock => {
        wait_ready(stream, PollFlags::OUT, deadline)?
      }
      Ok(count) => bytes = &bytes[count..],
      Err(error) => return Err(error),
    }
  }
  Ok(())
}

fn run(mut args: impl Iterator<Item = OsString>, stdin: impl Read) -> io::Result<Value> {
  if args.next().as_deref() != Some(OsStr::new("--socket")) {
    return Err(io::Error::other(USAGE));
  }
  let path = args.next().ok_or_else(|| io::Error::other(USAGE))?;
  let bytes = match args.next() {
    Some(_) if args.next().is_some() => return Err(io::Error::other(USAGE)),
    Some(arg) => arg.into_encoded_bytes(),
    None => {
      let mut bytes = Vec::new();
      stdin
        .take((MAX_COMMAND + 2) as u64)
        .read_to_end(&mut bytes)?;
      bytes
    }
  };
  if bytes.strip_suffix(b"\n").unwrap_or(&bytes).len() > MAX_COMMAND {
    return Err(io::Error::other(TOO_LARGE));
  }
  // Compact multiline stdin before framing it for the server.
  let command = parse(&bytes)?;
  let request = encode(&command)?;
  if request.len() > MAX_COMMAND + 1 {
    return Err(io::Error::other(TOO_LARGE));
  }
  let deadline = Instant::now() + CLIENT_TIMEOUT;
  // UnixStream has no connect_timeout. If a listener has stopped accepting,
  // this thread can only connect and hand back the socket, never send a late edit.
  let (sender, connected) = mpsc::sync_channel(1);
  thread::Builder::new().spawn(move || {
    let _ = sender.try_send(socket::connect(Path::new(&path)));
  })?;
  let mut stream = connected
    .recv_timeout(remaining(deadline)?)
    .map_err(|_| io::Error::other("Could not connect to the viewer in time."))??;
  write_message(&mut stream, &request, deadline)?;
  let deadline = if imports_frames(&command) {
    deadline + FRAME_TIMEOUT
  } else {
    deadline
  };
  read_message(&mut stream, usize::MAX, deadline)
}

pub(crate) fn client(args: impl Iterator<Item = OsString>) -> ExitCode {
  let result = run(args, io::stdin().lock()).unwrap_or_else(failure);
  print_result(io::stdout().lock(), &result)
}

fn print_result(mut stdout: impl Write, result: &Value) -> ExitCode {
  if serde_json::to_writer(&mut stdout, result).is_ok()
    && stdout.write_all(b"\n").is_ok()
    && stdout.flush().is_ok()
    && result.get("ok") == Some(&Value::Bool(true))
  {
    ExitCode::SUCCESS
  } else {
    ExitCode::FAILURE
  }
}
