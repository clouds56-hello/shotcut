use super::*;
use std::{
  fs::{self, Permissions},
  net::Shutdown,
  os::unix::{
    fs::{FileTypeExt, PermissionsExt, symlink},
    net::UnixListener,
  },
  path::PathBuf,
};
use tempfile::{TempDir, tempdir};

fn location() -> io::Result<(TempDir, PathBuf)> {
  let root = tempdir()?;
  fs::set_permissions(root.path(), Permissions::from_mode(0o700))?;
  let path = root.path().canonicalize()?.join("api");
  Ok((root, path))
}

fn next(server: &Server) -> Request {
  let deadline = Instant::now() + REPLY_TIMEOUT;
  loop {
    if let Some(request) = server.try_recv() {
      return request;
    }
    assert!(Instant::now() < deadline, "Missing request");
    thread::sleep(Duration::from_millis(5));
  }
}

#[test]
fn private_socket_is_exclusive_and_released_on_drop() -> io::Result<()> {
  let (_root, path) = location()?;
  let server = Server::bind(&path).unwrap();
  let metadata = path.symlink_metadata()?;
  assert!(metadata.file_type().is_socket());
  assert_eq!(metadata.permissions().mode() & 0o7777, 0o600);
  assert!(Server::bind(&path).is_err());
  drop(server);
  assert!(!path.exists());
  let server = Server::bind(&path).unwrap();
  fs::remove_file(&path)?;
  let replacement = UnixListener::bind(&path)?;
  drop(server);
  assert!(path.symlink_metadata()?.file_type().is_socket());
  drop(replacement);
  assert!(Server::bind(&path).is_err());
  assert!(path.exists());
  Ok(())
}

#[test]
fn rejects_public_missing_linked_and_oversized_locations_without_overwriting() -> io::Result<()> {
  let (root, path) = location()?;
  let dir = path.parent().unwrap();
  fs::set_permissions(root.path(), Permissions::from_mode(0o750))?;
  assert!(Server::bind(&path).is_err());
  fs::set_permissions(root.path(), Permissions::from_mode(0o700))?;
  assert!(Server::bind(&dir.join("absent/api")).is_err());
  assert!(Server::bind(&dir.join("x".repeat(104))).is_err());
  let alias = dir.join("link");
  symlink(dir, &alias)?;
  assert!(Server::bind(&alias.join("api")).is_err());
  assert!(!path.exists());
  let target = dir.join("file");
  fs::write(&target, "keep")?;
  symlink(&target, &path)?;
  for existing in [&path, &target] {
    assert!(Server::bind(existing).is_err());
    assert!(socket::connect(existing).is_err());
  }
  assert!(path.is_symlink());
  assert_eq!(fs::read_to_string(target)?, "keep");
  Ok(())
}

#[test]
fn client_handles_arguments_multiline_stdin_and_responses_larger_than_commands() -> io::Result<()> {
  let (_root, path) = location()?;
  let server = Server::bind(&path).unwrap();
  let args = [OsString::from("--socket"), path.into_os_string()];
  let stdin_args = args.clone();
  let client = thread::spawn(move || {
    run(
      stdin_args.into_iter(),
      &b"{\n  \"action\":\"state\"\n}\n"[..],
    )
  });
  let request = next(&server);
  assert_eq!(request.command, json!({"action": "state"}));
  request.respond(json!({"ok": true, "text": "x".repeat(MAX_COMMAND + 1)}));
  let received = client.join().unwrap()?;
  assert_eq!(received["text"].as_str().unwrap().len(), MAX_COMMAND + 1);
  let client = thread::spawn(move || {
    run(
      args
        .into_iter()
        .chain([OsString::from(r#"{"action":"missing"}"#)]),
      io::empty(),
    )
  });
  let request = next(&server);
  assert_eq!(request.command["action"], "missing");
  let error = json!({"ok": false, "error": "Unknown command."});
  request.respond(error.clone());
  assert_eq!(client.join().unwrap()?, error);
  Ok(())
}

#[test]
fn cli_writes_one_line_and_only_accepts_an_explicit_success() {
  for (result, expected) in [
    (json!({"ok": true}), ExitCode::SUCCESS),
    (json!({"ok": "true"}), ExitCode::FAILURE),
    (json!({}), ExitCode::FAILURE),
    (failure(io::Error::other("Bad\ncommand")), ExitCode::FAILURE),
  ] {
    let mut stdout = Vec::new();
    assert_eq!(print_result(&mut stdout, &result), expected);
    assert_eq!(stdout, encode(&result).unwrap());
  }
}

#[test]
fn silent_peers_cannot_hold_a_worker_past_its_deadline() -> io::Result<()> {
  let (mut stream, _peer) = UnixStream::pair()?;
  stream.set_nonblocking(true)?;
  let deadline = Instant::now() + Duration::from_millis(25);
  assert_eq!(
    read_message(&mut stream, 1024, deadline)
      .unwrap_err()
      .kind(),
    io::ErrorKind::TimedOut
  );
  Ok(())
}

#[test]
fn a_stalled_client_does_not_block_the_next_request() -> io::Result<()> {
  let (_root, path) = location()?;
  let server = Server::bind(&path).unwrap();
  let mut stalled = socket::connect(&path)?;
  stalled.write_all(b"{")?;
  let mut other = socket::connect(&path)?;
  other.write_all(b"{}\n")?;
  next(&server).respond(json!({"ok": true}));
  let response = read_message(&mut other, 1024, Instant::now() + REPLY_TIMEOUT)?;
  assert_eq!(response["ok"], true);
  Ok(())
}

#[test]
fn invalid_and_oversized_messages_never_reach_the_viewer() -> io::Result<()> {
  let (_root, path) = location()?;
  let server = Server::bind(&path).unwrap();
  let oversize = vec![b' '; MAX_COMMAND + 1];
  for bytes in [&b"invalid\n"[..], b"{}", &oversize] {
    let mut stream = socket::connect(&path)?;
    let deadline = Instant::now() + CLIENT_TIMEOUT;
    write_message(&mut stream, bytes, deadline)?;
    if bytes == b"{}" {
      stream.shutdown(Shutdown::Write)?;
    }
    let reply = read_message(&mut stream, 1024, deadline)?;
    assert_eq!(reply["ok"], false);
    assert!(reply["error"].is_string());
    assert!(server.try_recv().is_none());
  }
  let args = [OsString::from("--socket"), path.into_os_string()];
  assert!(run(args.into_iter(), &oversize[..]).is_err());
  assert!(run(std::iter::empty(), io::empty()).is_err());
  Ok(())
}

#[test]
fn exact_request_limit_is_accepted_and_only_one_line_is_dispatched() -> io::Result<()> {
  let (_root, path) = location()?;
  let server = Server::bind(&path).unwrap();
  let mut stream = socket::connect(&path)?;
  let mut bytes = vec![b' '; MAX_COMMAND - 2];
  bytes.extend_from_slice(b"{}\n{}\n");
  let deadline = Instant::now() + CLIENT_TIMEOUT;
  write_message(&mut stream, &bytes, deadline)?;
  let request = next(&server);
  assert_eq!(request.command, json!({}));
  request.respond(json!({"ok": true}));
  assert_eq!(read_message(&mut stream, 1024, deadline)?["ok"], true);
  assert!(server.try_recv().is_none());
  Ok(())
}

#[test]
fn expired_commands_are_discarded_before_the_next_live_command() -> io::Result<()> {
  let (_root, path) = location()?;
  let mut server = Server::bind(&path).unwrap();
  let (sender, requests) = mpsc::sync_channel(2);
  server.requests = requests;
  let (reply, answers) = mpsc::sync_channel(1);
  for (command, expires) in [(1, Instant::now()), (2, Instant::now() + REPLY_TIMEOUT)] {
    sender
      .try_send(Request {
        command: json!(command),
        expires,
        reply: reply.clone(),
      })
      .unwrap();
  }
  let live = server.try_recv().unwrap();
  assert_eq!(live.command, 2);
  live.respond(json!(true));
  assert!(matches!(answers.try_recv(), Ok(Reply::Complete(value)) if value == true));
  assert!(server.try_recv().is_none());
  Ok(())
}

#[test]
fn png_import_widens_only_the_reply_window_after_acknowledgement() {
  let command = json!({"op":"scene","action":"import_frames","paths":[],"fps":24});
  let (sender, receiver) = mpsc::sync_channel(1);
  assert!(dispatch(&sender, command.clone(), Duration::ZERO).is_err());
  assert!(receiver.recv().unwrap().begin_frame_import().is_none());
  let result = thread::spawn(move || dispatch(&sender, command, REPLY_TIMEOUT));
  let request = receiver.recv().unwrap();
  assert!(request.begin_frame_import().is_some());
  request.respond(json!({"ok":true,"data":123}));
  assert_eq!(result.join().unwrap().unwrap()["data"], 123);
  assert!(!imports_frames(&json!({"op":"scene","action":"apply"})));
}

#[test]
fn render_timeout_suggests_a_read_without_dispatching_a_second_request() {
  let (sender, pending) = mpsc::sync_channel(1);
  for action in ["frame", "range", "export", "status", "cancel"] {
    let mut request = json!({"op":"render","action":action});
    let mut status = json!({"op":"render","action":"status"});
    if matches!(action, "status" | "cancel") {
      request["id"] = json!(17);
      status["id"] = json!(17);
    } else {
      request["output"] = json!("local-movie.mp4");
    }
    let result = dispatch(&sender, request.clone(), Duration::ZERO).unwrap();
    assert_eq!(result["ok"], false);
    assert_eq!(result["code"], "viewer_timeout");
    assert_eq!(result["status_request"], status);
    assert!(!result.to_string().contains("local-movie"));
    let queued = pending.try_recv().unwrap();
    assert_eq!(queued.command, request);
    assert!(queued.expires <= Instant::now());
    assert!(pending.try_recv().is_err());
  }
  assert!(
    dispatch(
      &sender,
      json!({"op":"scene","action":"apply"}),
      Duration::ZERO
    )
    .is_err()
  );
  assert!(render_inquiry(&json!({"op":"render","action":"status","id":"wrong"})).is_none());
  assert_eq!(
    render_inquiry(&json!({"op":"render","action":"status"})),
    Some(json!({"op":"render","action":"status"}))
  );
}
