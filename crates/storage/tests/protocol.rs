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
  let drive = FileSystem::remote(addr);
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
      .any(|e| e.name == "read.bin" && !e.directory)
  );
  assert!(drive.stat_blocking("linked.bin").is_err());
  let (member, stamp) = drive.stat_blocking("雪 A/read.bin")?;
  let file = member.open_blocking(stamp)?;
  assert_eq!(file.len(), 251 * 9000);
  file.check()?;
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
  assert_eq!(member.stat()?, stamp);
  file.check()?;
  Ok(())
}
