//! An isolated process keeps the fixture accounts out of other tests.
//! The servers classify requests without validating or recording secrets.
#[path = "../../../tools/fixtures/storage.rs"]
mod fixture;

use fixture::Server;
use review_storage::{Address, FileSystem, Service};
use std::{io, process::Command, sync::atomic::Ordering::SeqCst};

const FIXTURE: &str = "CLIP_REVIEW_LOOPBACK_ACCOUNTS";

#[test]
fn service_logins_are_scoped_and_never_follow_redirects() -> io::Result<()> {
  if let Ok(data) = std::env::var(FIXTURE) {
    let endpoints: [String; 6] = serde_json::from_str(&data)?;
    for (n, uri) in endpoints.iter().enumerate() {
      let address = Address::parse(uri)?;
      assert!(address.is_loopback() && matches!(address.service(), Service::WebDav | Service::S3));
      let drive = FileSystem::remote(address);
      if n >= 4 {
        assert!(drive.check_blocking().is_err());
        continue;
      }
      drive.check_blocking()?;
      let (member, stamp) = drive.stat_blocking("clip")?;
      let file = member.open_blocking(stamp)?;
      assert_eq!(file.read_into_at(1, &mut [0; 2])?, 2);
    }
    return Ok(());
  }

  let dav = Server::start()?;
  let bucket = Server::start()?;
  let public = Server::start()?;
  let redirect = Server::start()?;
  let outside = Server::start()?;
  for server in [&dav, &bucket, &public, &outside] {
    server.put("clip", vec![1u8; 10]);
  }
  redirect.redirect_to(&outside);
  let uris = [
    dav.dav(),
    bucket.s3(),
    public.dav(),
    public.s3(),
    redirect.dav(),
    redirect.s3(),
  ];
  let mut accounts = serde_json::Map::new();
  for n in [0, 1, 4, 5] {
    let scope = Address::parse(&uris[n])?.credential_target();
    accounts.insert(
      scope.strip_prefix("Clip Review V2/").unwrap().to_owned(),
      serde_json::json!({
        "username":format!("test-account-{n}"),"password":format!("fixture-{n}"),
        "region":"eu-west-2","session_token":"disposable"
      }),
    );
  }
  let status = Command::new(std::env::current_exe()?)
    .args([
      "--exact",
      "--nocapture",
      "service_logins_are_scoped_and_never_follow_redirects",
    ])
    .env(FIXTURE, serde_json::to_string(&uris)?)
    .env(
      "CLIP_REVIEW_STORAGE_AUTH",
      serde_json::to_string(&accounts)?,
    )
    .env("AWS_ACCESS_KEY_ID", "ambient-fixture")
    .env("AWS_SECRET_ACCESS_KEY", "ambient-fixture")
    .env("AWS_SESSION_TOKEN", "ambient-fixture")
    .stdout(std::process::Stdio::null())
    .status()?;
  assert!(status.success());
  for (server, expected) in [
    (&dav, &dav.stats().basic),
    (&bucket, &bucket.stats().signed),
    (&public, &public.stats().anonymous),
  ] {
    assert!(server.stats().ranges.load(SeqCst) > 0);
    assert_eq!(server.stats().requests.load(SeqCst), expected.load(SeqCst));
  }
  assert!(redirect.stats().basic.load(SeqCst) > 0);
  assert!(redirect.stats().signed.load(SeqCst) > 0);
  assert_eq!(outside.stats().requests.load(SeqCst), 0);
  Ok(())
}
