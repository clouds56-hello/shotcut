//! Opt-in protocol test for disposable loopback shares only. The account
//! and host key are provisioned by the test runner outside the repository.
use review_storage::{Address, FileSystem, MAX_READ, Service};
use std::io::{self, Read, Seek, SeekFrom};

#[test]
#[ignore = "needs the generated, authenticated loopback SMB or SFTP fixture"]
fn seek_concurrently_over_an_authenticated_folder() -> io::Result<()> {
  let addr =
    Address::parse(&std::env::var("CLIP_REVIEW_TEST_SHARE").expect("Set a loopback fixture"))?;
  assert!(addr.is_loopback() && matches!(addr.service(), Service::Smb | Service::Sftp));
  let source = tempfile::Builder::new().prefix("generated-").tempdir_in(
    std::env::var_os("CLIP_REVIEW_TEST_SOURCE").expect("Set the local side of the fixture"),
  )?;
  let path = source.path().join("originals");
  std::fs::create_dir_all(path.join("雪 A"))?;
  let data = (0..251 * 9000).map(|i| (i % 251) as u8).collect::<Vec<_>>();
  std::fs::write(path.join("雪 A/read.bin"), &data)?;
  std::fs::write(source.path().join("ungranted"), b"outside")?;
  #[cfg(unix)]
  std::os::unix::fs::symlink("../ungranted", path.join("linked.bin"))?;
  let segment = source.path().file_name().unwrap().to_str().unwrap();
  let drive = FileSystem::remote(Address::parse(&format!(
    "{}/{segment}/originals",
    addr.as_str()
  ))?);
  drive.check_blocking()?;
  assert!(
    drive
      .list_blocking("")?
      .iter()
      .any(|e| e.name == "雪 A" && e.directory)
  );
  assert!(drive.list_blocking("snow-no-such-folder").is_err());
  assert!(
    drive
      .list_blocking("雪 A")?
      .iter()
      .any(|e| e.name == "read.bin" && !e.directory && e.bytes == Some(data.len() as u64))
  );
  #[cfg(unix)]
  assert!(drive.stat_blocking("linked.bin").is_err());
  let (member, stamp) = drive.stat_blocking("雪 A/read.bin")?;
  let file = member.open_blocking(stamp)?;
  assert_eq!(file.len(), 251 * 9000);
  file.check_blocking()?;
  std::thread::scope(|scope| -> io::Result<()> {
    let mut workers = vec![];
    for start in [0, 774001, 1700002] {
      let mut cursor = file.cursor();
      workers.push(scope.spawn(move || -> io::Result<()> {
        cursor.seek(SeekFrom::Start(start))?;
        let mut data = Vec::new();
        cursor.take(MAX_READ as u64).read_to_end(&mut data)?;
        assert_eq!(data.len(), MAX_READ.min(251 * 9000 - start as usize));
        assert!(
          data
            .iter()
            .enumerate()
            .all(|(i, b)| *b == ((start as usize + i) % 251) as u8)
        );
        Ok(())
      }));
    }
    for worker in workers {
      worker.join().unwrap()?;
    }
    Ok(())
  })?;
  assert_eq!(member.stat_blocking()?, stamp);
  let (path, pending) = drive.start_remote_stat("雪 A/read.bin")?.unwrap();
  let mut visited = 0;
  file.visit_ranges_blocking((0..16).map(|n| (n * 131072, 131072)), |at, bytes| {
    assert!(bytes == &data[at as usize..at as usize + bytes.len()]);
    visited += 1;
    Ok(())
  })?;
  assert_eq!(visited, 16);
  assert!(path == member && pending.finish()? == stamp);
  file.check_blocking()?;
  Ok(())
}

#[cfg(unix)]
#[test]
#[ignore = "needs the local side of the generated loopback SFTP fixture"]
fn an_open_reader_must_not_follow_a_swapped_sftp_link() -> io::Result<()> {
  let addr = Address::parse(&std::env::var("CLIP_REVIEW_TEST_SHARE").unwrap())?;
  assert!(addr.is_loopback() && addr.service() == Service::Sftp);
  let dir = tempfile::Builder::new()
    .prefix("generated-")
    .tempdir_in(std::env::var_os("CLIP_REVIEW_TEST_SOURCE").unwrap())?;
  let inner = dir.path().join("granted");
  std::fs::create_dir(&inner)?;
  let granted = inner.join("take");
  let target = dir.path().join("outside");
  std::fs::write(&granted, b"take")?;
  std::fs::write(&target, b"else")?;
  let file = std::fs::File::options().write(true).open(&target)?;
  file.set_modified(granted.metadata()?.modified()?)?;
  drop(file);
  let segment = dir.path().file_name().unwrap().to_str().unwrap();
  let drive = FileSystem::remote(Address::parse(&format!(
    "{}/{segment}/granted",
    addr.as_str()
  ))?);
  let (member, version) = drive.stat_blocking("take")?;
  let reader = member.open_blocking(version)?;
  std::fs::rename(&granted, inner.join("away"))?;
  std::os::unix::fs::symlink("../outside", &granted)?;
  assert!(reader.read_into_at(0, &mut [0; 4]).is_err());
  assert!(reader.check_blocking().is_err());
  assert!(member.stat_blocking().is_err());
  Ok(())
}
