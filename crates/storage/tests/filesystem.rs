use review_storage::{FileSystem, MAX_READ};
use std::{
  fs,
  io::{self, Read, Seek, SeekFrom},
};

#[tokio::test]
async fn positioned_reads_are_independent_bounded_and_do_not_write() -> io::Result<()> {
  let dir = tempfile::tempdir()?;
  let root = dir.path().canonicalize()?;
  let data = (0..MAX_READ * 2)
    .map(|n| (n % 251) as u8)
    .collect::<Vec<_>>();
  fs::create_dir(root.join("雪"))?;
  fs::write(root.join("雪/take 1.bin"), &data)?;
  fs::write(root.join(".metadata"), [])?;
  let drive = FileSystem::native(root.clone());
  drive.check().await?;
  let listing = drive.list("").await?;
  assert_eq!(listing.len(), 1);
  assert_eq!(listing[0].name, "雪");
  assert!(listing[0].directory);
  assert_eq!(drive.list("雪").await?[0].name, "take 1.bin");
  let (member, revision) = drive.stat("雪/take 1.bin").await?;
  let file = drive.open("雪/take 1.bin").await?;
  file.check().await?;
  assert_eq!(member.stat().await?, revision);
  assert_eq!(file.len(), data.len() as u64);
  let (head, tail) = tokio::join!(
    file.read_at(2, usize::MAX),
    file.read_at(file.len() - 27, 200)
  );
  assert!(head?.as_ref() == &data[2..MAX_READ + 2]);
  assert!(tail?.as_ref() == &data[data.len() - 27..]);
  assert!(file.read_at(u64::MAX, 12).await?.is_empty());
  assert!(file.read_at(0, 0).await?.is_empty());
  assert_eq!(fs::read_dir(root)?.count(), 2);
  Ok(())
}

#[test]
fn cursors_are_independent_and_replacement_invalidates_a_stamp() -> io::Result<()> {
  let dir = tempfile::tempdir()?;
  let root = dir.path().canonicalize()?;
  let path = root.join("source");
  fs::write(&path, b"0123456789")?;
  let drive = FileSystem::native(root.clone());
  let (member, stamp) = drive.stat_blocking("source")?;
  let opened = member.open_blocking(stamp)?;
  let (mut first, mut other) = (opened.cursor(), opened.cursor());
  first.seek(SeekFrom::End(-2))?;
  let mut buf = [0; 2];
  first.read_exact(&mut buf)?;
  assert_eq!(&buf, b"89");
  assert_eq!(first.read(&mut buf)?, 0);
  assert!(other.seek(SeekFrom::Current(-1)).is_err());
  other.read_exact(&mut buf)?;
  assert_eq!(&buf, b"01");
  opened.check_blocking()?;
  fs::rename(&path, root.join("old"))?;
  fs::write(&path, b"abcdefghij")?;
  assert!(member.open_blocking(stamp).is_err());
  assert_ne!(member.stat_blocking()?, stamp);
  first.seek(SeekFrom::Start(3))?;
  first.read_exact(&mut buf)?;
  assert_eq!(&buf, b"34");
  Ok(())
}

#[test]
fn cancel_native_enumeration_between_entries_without_returning_a_partial_list() -> io::Result<()> {
  let dir = tempfile::tempdir()?;
  let root = dir.path().canonicalize()?;
  for name in ["one", "two", "three"] {
    fs::write(root.join(name), [])?;
  }
  let drive = FileSystem::native(root);
  let checks = std::cell::Cell::new(0);
  let result = drive.list_blocking_while("", || {
    checks.set(checks.get() + 1);
    checks.get() < 3
  });
  assert_eq!(result.unwrap_err().kind(), io::ErrorKind::Interrupted);
  assert_eq!(drive.list_blocking("")?.len(), 3);
  Ok(())
}

#[test]
fn missing_members_and_escapes_are_not_created_or_listed() -> io::Result<()> {
  let dir = tempfile::tempdir()?;
  let root = dir.path().canonicalize()?.join("card");
  let drive = FileSystem::native(root.clone());
  assert!(drive.list_blocking("").is_err());
  assert!(!root.exists());
  fs::create_dir(&root)?;
  for name in [
    "../outside",
    "./track",
    "/absolute",
    "x//y",
    "C:/file",
    "smb://a/b",
    r"a\b",
    "x:stream",
    "bad\nname",
  ] {
    assert!(drive.stat_blocking(name).is_err());
    assert!(drive.list_blocking(name).is_err());
  }
  #[cfg(unix)]
  {
    let target = dir.path().join("external");
    fs::create_dir(&target)?;
    fs::write(target.join("ungranted"), [])?;
    std::os::unix::fs::symlink(&target, root.join("link"))?;
    assert!(drive.list_blocking("link").is_err());
    assert!(drive.stat_blocking("link/ungranted").is_err());
  }
  assert!(drive.list_blocking("")?.is_empty());
  Ok(())
}
