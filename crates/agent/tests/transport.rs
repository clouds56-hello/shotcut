#![cfg(target_os = "macos")]
use review_agent::{
  Session,
  transport::{Server, call},
};
use review_core::Id;
use review_store::History;
use serde_json::{Value, json};
use std::{
  fs,
  os::unix::{
    fs::PermissionsExt,
    net::{UnixListener, UnixStream},
  },
  process::Command,
};

#[test]
fn connected_and_standalone_clients_share_one_authoritative_working_file() {
  let tmp = tempfile::tempdir().unwrap();
  let dir = tmp.path().canonicalize().unwrap();
  let socket = dir.join("a");
  let path = dir.join("film.review");
  let working = dir.join("try.changes");
  let h = History::create(&path).unwrap();
  let head = h.head(&"main".parse::<Id>().unwrap()).unwrap();
  let copy = h.checkout(head, &working).unwrap();
  let session = Session {
    project: Some(path),
    working: Some(working),
    ..Default::default()
  };
  fs::set_permissions(&dir, fs::Permissions::from_mode(0o755)).unwrap();
  assert!(Server::bind(&socket, |_| unreachable!()).is_err());
  fs::set_permissions(&dir, fs::Permissions::from_mode(0o700)).unwrap();
  let server = Server::bind(&socket, move |request| session.respond(request)).unwrap();
  assert_eq!(
    fs::metadata(&socket).unwrap().permissions().mode() & 0o777,
    0o600
  );
  assert!(Server::bind(&socket, |_| unreachable!()).is_err());
  let _stalled = UnixStream::connect(&socket).unwrap();
  let status = call(&socket, br#"{"op":"status"}"#).unwrap().data.unwrap();
  let update = json!({"op":"apply","token":status["token"],"edits":[
    {"op":"create","id":"art","name":"First","object":{"kind":"media","path":"a.png","media":{"kind":"image","size":{"width":10,"height":10}}}}
  ]});
  let out = Command::new(env!("CARGO_BIN_EXE_review-agent"))
    .arg("--socket")
    .arg(&socket)
    .arg(serde_json::to_string_pretty(&update).unwrap())
    .output()
    .unwrap();
  let reply: Value = serde_json::from_slice(&out.stdout).unwrap();
  assert!(reply["ok"] == true, "{reply}");
  assert_eq!(reply["data"]["token"], json!(copy.status().unwrap().token));
  assert_eq!(copy.state().unwrap().project.entries().count(), 1);
  let stale = call(&socket, &serde_json::to_vec(&update).unwrap()).unwrap();
  assert_eq!(stale.error.unwrap()["code"], "stale_working_copy");
  drop(server);
  assert!(!socket.exists());
}

#[test]
fn closing_a_server_leaves_a_replacement_and_unrelated_files_alone() {
  let root = tempfile::tempdir().unwrap();
  let dir = root.path().canonicalize().unwrap();
  fs::set_permissions(&dir, fs::Permissions::from_mode(0o700)).unwrap();
  let socket = dir.join("a");
  let server = Server::bind(&socket, |_| unreachable!()).unwrap();
  fs::remove_file(&socket).unwrap();
  let _replacement = UnixListener::bind(&socket).unwrap();
  drop(server);
  assert!(socket.exists());
  let unrelated = dir.join("ordinary");
  fs::write(&unrelated, b"keep").unwrap();
  assert!(Server::bind(&unrelated, |_| unreachable!()).is_err());
  assert_eq!(fs::read(unrelated).unwrap(), b"keep");
}

#[test]
fn only_the_installed_app_can_reclaim_its_abandoned_socket() -> anyhow::Result<()> {
  use review_agent::transport::InstalledEndpoint;
  let tmp = tempfile::tempdir()?;
  let path = tmp.path().canonicalize()?;
  fs::set_permissions(&path, fs::Permissions::from_mode(0o700))?;
  let socket = path.join("review.sock");

  let lease = InstalledEndpoint::claim(&path)?;
  assert_eq!(lease.path(), socket);
  assert!(InstalledEndpoint::claim(&path).is_err());
  let listener = UnixListener::bind(&socket)?;
  fs::set_permissions(&socket, fs::Permissions::from_mode(0o600))?;
  drop(lease);
  assert!(InstalledEndpoint::claim(&path).is_err());
  assert!(socket.exists());
  drop(listener);
  assert!(Server::bind(&socket, |_| unreachable!()).is_err());
  fs::set_permissions(&socket, fs::Permissions::from_mode(0o660))?;
  assert!(InstalledEndpoint::claim(&path).is_err());
  assert!(socket.exists());
  fs::set_permissions(&socket, fs::Permissions::from_mode(0o600))?;
  let lease = InstalledEndpoint::claim(&path)?;
  assert!(!socket.exists());
  let server = Server::bind(lease.path(), |_| unreachable!())?;
  drop(server);
  drop(lease);
  fs::write(&socket, b"preserve")?;
  assert!(InstalledEndpoint::claim(&path).is_err());
  assert_eq!(fs::read(&socket)?, b"preserve");
  Ok(())
}

#[test]
fn the_last_request_cannot_interrupt_an_edit_or_lose_its_reply() -> anyhow::Result<()> {
  use std::{
    sync::{Arc, Mutex, OnceLock, Weak, mpsc},
    thread,
    time::{Duration, Instant},
  };
  let tmp = tempfile::tempdir()?;
  let dir = tmp.path().canonicalize()?;
  fs::set_permissions(&dir, fs::Permissions::from_mode(0o700))?;
  let socket = dir.join("handoff");
  let handle = Arc::new(OnceLock::<Weak<Server>>::new());
  let owner = handle.clone();
  let (started, running) = mpsc::sync_channel(1);
  let (finish, wait) = mpsc::sync_channel(1);
  let wait = Mutex::new(wait);
  let server = Arc::new(Server::bind(&socket, move |bytes| {
    let server = owner.get().unwrap().upgrade().unwrap();
    let data = match bytes {
      br#"{"op":"write"}"# => {
        started.send(()).unwrap();
        wait
          .lock()
          .unwrap()
          .recv_timeout(Duration::from_secs(5))
          .unwrap();
        json!("saved")
      }
      br#"{"op":"fail"}"# => match server.finish_request(|| Err::<(), _>("save failed")) {
        Err("save failed") => json!("retry"),
        Ok(None) => json!("busy"),
        _ => unreachable!(),
      },
      _ => {
        let reply = server.finish_request(|| Ok::<_, ()>(json!("bye"))).unwrap();
        assert!(!server.drained());
        reply.unwrap_or(json!("busy"))
      }
    };
    review_agent::Response {
      ok: true,
      data: Some(data),
      error: None,
    }
  })?);
  handle.set(Arc::downgrade(&server)).unwrap();
  let path = socket.clone();
  let job = thread::spawn(move || call(&path, br#"{"op":"write"}"#));
  running.recv_timeout(Duration::from_secs(5))?;
  assert_eq!(
    call(&socket, br#"{"op":"handoff"}"#)?.data,
    Some(json!("busy"))
  );
  finish.send(())?;
  assert_eq!(job.join().unwrap()?.data, Some(json!("saved")));
  let until = Instant::now() + Duration::from_secs(5);
  while call(&socket, br#"{"op":"fail"}"#)?.data != Some(json!("retry")) {
    assert!(Instant::now() < until);
    thread::yield_now();
  }
  assert!(!server.drained());
  while call(&socket, br#"{"op":"handoff"}"#)?.data != Some(json!("bye")) {
    assert!(Instant::now() < until);
    thread::yield_now();
  }
  while !server.drained() {
    assert!(Instant::now() < until);
    thread::yield_now();
  }
  drop(server);
  assert!(!socket.exists());
  Ok(())
}
