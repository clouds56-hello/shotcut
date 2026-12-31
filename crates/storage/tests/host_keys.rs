use review_storage::{Address, FileSystem, Service};
use russh::{
  keys::{Algorithm, PrivateKey},
  server::{self, Auth},
};
use std::{
  fs, io,
  process::{Command, Stdio},
  sync::{
    Arc,
    atomic::{AtomicUsize, Ordering::SeqCst},
  },
  time::Duration,
};
use tokio::net::TcpListener;

// Count password requests without inspecting or recording their contents.
struct Reject(Arc<AtomicUsize>);

impl server::Handler for Reject {
  type Error = russh::Error;

  async fn auth_password(&mut self, _: &str, _: &str) -> Result<Auth, Self::Error> {
    self.0.fetch_add(1, SeqCst);
    Ok(Auth::reject())
  }
}

#[tokio::test]
async fn sftp_verifies_the_host_before_sending_a_password() -> Result<(), Box<dyn std::error::Error>>
{
  const FIXTURE: &str = "CLIP_REVIEW_SFTP_HOST_FIXTURE";
  if let Ok(origin) = std::env::var(FIXTURE) {
    let address = Address::parse(&format!("{origin}/takes"))?;
    assert!(address.is_loopback() && address.service() == Service::Sftp);
    let error = FileSystem::remote(address).check().await.unwrap_err();
    assert_eq!(error.kind(), io::ErrorKind::PermissionDenied);
    let message = error.to_string();
    let trusted = std::env::var("CLIP_REVIEW_SFTP_CASE")? == "trusted";
    assert_eq!(message.contains("known_hosts"), !trusted);
    assert_eq!(message.contains("No password was sent"), !trusted);
    assert!(!message.contains("127.0.0.1") && !message.contains("disposable"));
    return Ok(());
  }

  let host = PrivateKey::random(&mut rand::rng(), Algorithm::Ed25519)?;
  let other = PrivateKey::random(&mut rand::rng(), Algorithm::Ed25519)?;
  let listener = TcpListener::bind("127.0.0.1:0").await?;
  let port = listener.local_addr()?.port();
  let origin = format!("sftp://127.0.0.1:{port}");
  let line = |key: &PrivateKey, port: u16| -> Result<String, russh::keys::ssh_key::Error> {
    Ok(format!(
      "[127.0.0.1]:{port} {}\n",
      key.public_key().to_openssh()?
    ))
  };
  let trusted = line(&host, port)?;
  let cases = [
    ("unknown", String::new()),
    ("other port", line(&host, 1)?),
    ("changed", line(&other, port)?),
    ("revoked", format!("{trusted}@revoked {trusted}")),
    ("trusted", trusted),
  ];
  let config = Arc::new(server::Config {
    keys: vec![host],
    auth_rejection_time: Duration::ZERO,
    auth_rejection_time_initial: Some(Duration::ZERO),
    ..Default::default()
  });
  let attempts = Arc::new(AtomicUsize::new(0));
  let count = attempts.clone();
  let server = tokio::spawn(async move {
    while let Ok((socket, _)) = listener.accept().await {
      let handler = Reject(count.clone());
      let config = config.clone();
      tokio::spawn(async move {
        if let Ok(session) = server::run_stream(config, socket, handler).await {
          let _ = session.await;
        }
      });
    }
  });

  // Each child has its own home. No parallel test or user key file is affected.
  let account = serde_json::json!({ &origin: {"username":"fixture","password":"disposable"} });
  for (case, contents) in cases {
    let home = tempfile::tempdir()?;
    let ssh = home.path().join(".ssh");
    fs::create_dir(&ssh)?;
    let path = ssh.join("known_hosts");
    fs::write(&path, &contents)?;
    let mut child = Command::new(std::env::current_exe()?);
    child
      .args([
        "--exact",
        "sftp_verifies_the_host_before_sending_a_password",
        "--nocapture",
      ])
      .env("HOME", home.path())
      .env("USERPROFILE", home.path())
      .env("CLIP_REVIEW_STORAGE_AUTH", account.to_string())
      .env("CLIP_REVIEW_SFTP_CASE", case)
      .env(FIXTURE, &origin)
      .stdout(Stdio::null());
    let status = tokio::task::spawn_blocking(move || child.status()).await??;
    assert!(status.success(), "{case}");
    assert_eq!(fs::read_to_string(path)?, contents);
    assert_eq!(
      attempts.swap(0, SeqCst),
      usize::from(case == "trusted"),
      "{case}"
    );
  }
  server.abort();
  Ok(())
}
