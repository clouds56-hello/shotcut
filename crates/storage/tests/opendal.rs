#[path = "../../../tools/fixtures/storage.rs"]
mod fixture;

use fixture::Server;
use review_storage::{Address, FileSystem, MAX_READ};
use std::{
  io::{self, Read, Seek, SeekFrom},
  sync::atomic::Ordering::SeqCst,
  time::Duration,
};

#[tokio::test]
async fn webdav_and_s3_check_list_and_read_only_conditional_ranges() -> io::Result<()> {
  let server = Server::start()?;
  let data = (0..MAX_READ * 2)
    .map(|n| (n % 233) as u8)
    .collect::<Vec<_>>();
  let name = "雪 A/take #1.bin";
  server.put(name, data.clone());
  for uri in [server.dav(), server.s3()] {
    let drive = FileSystem::remote(Address::parse(&uri)?);
    drive.check().await?;
    let list = drive.list("").await?;
    assert_eq!(list.len(), 1);
    assert_eq!(list[0].name, "雪 A");
    assert!(list[0].directory);
    let children = drive.list("雪 A").await?;
    assert_eq!(children[0].name, "take #1.bin");
    assert!(!children[0].directory);
    let reader = drive.open(name).await?;
    let (first, last) = tokio::join!(
      reader.read_at(1234, 711),
      reader.read_at(reader.len() - 100, 999)
    );
    assert!(first?.as_ref() == &data[1234..1945]);
    assert!(last?.as_ref() == &data[data.len() - 100..]);
    assert!(reader.read_at(reader.len(), 11).await?.is_empty());
    assert!(drive.open("missing").await.is_err());
    assert!(drive.open("../another").await.is_err());
    server.put(name, data.clone());
    assert!(reader.read_at(0, 8).await.is_err());
    assert_ne!(reader.stamp(), drive.open(name).await?.stamp());
  }
  let stats = server.stats();
  assert_eq!(stats.unexpected.load(SeqCst), 0);
  assert_eq!(stats.ranges.load(SeqCst), 4);
  assert_eq!(stats.conditional.load(SeqCst), 6);
  assert_eq!(stats.largest.load(SeqCst), 711);
  Ok(())
}

#[test]
fn sync_bridge_buffers_small_reads_and_refuses_wrong_ranges_and_escapes() -> io::Result<()> {
  let server = Server::start()?;
  server.put("take.bin", vec![9u8; MAX_READ * 2]);
  let drive = FileSystem::remote(Address::parse(&server.dav())?);
  let (file, stamp) = drive.stat_blocking("take.bin")?;
  let reconnected = FileSystem::remote(Address::parse(&server.dav())?);
  assert!(drive.same_mapping(&drive.clone()));
  assert!(!drive.same_mapping(&reconnected));
  assert!(file == drive.stat_blocking("take.bin")?.0);
  assert!(file != reconnected.stat_blocking("take.bin")?.0);
  let input = file.open_blocking(stamp)?;
  input.check()?;
  let mut cursor = input.cursor();
  for i in [10, 55, 24, 511] {
    cursor.seek(SeekFrom::Start(i))?;
    cursor.read_exact(&mut [0; 6])?;
  }
  let stats = server.stats();
  assert_eq!(stats.ranges.load(SeqCst), 1);
  assert_eq!(stats.largest.load(SeqCst), 65536);
  for fault in [&stats.ignore_range, &stats.wrong_offset, &stats.stale_tag] {
    fault.store(true, SeqCst);
    assert!(input.read_into_at(99, &mut [0; 8]).is_err());
    fault.store(false, SeqCst);
  }
  stats.malformed.store(true, SeqCst);
  assert!(drive.list_blocking("").is_err());
  stats.offline.store(true, SeqCst);
  let error = input.check().unwrap_err();
  assert!(!error.to_string().contains("127.0.0.1"));
  stats.offline.store(false, SeqCst);
  input.check()?;
  server.put("take.bin", vec![8u8; MAX_READ * 2]);
  assert!(input.check().is_err());
  assert!(file.open_blocking(stamp).is_err());
  Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn concurrent_reads_are_bounded_and_cancelled_reads_do_not_strand_slots() -> io::Result<()> {
  let server = Server::start()?;
  server.put("take", vec![1u8; 5000]);
  let file = FileSystem::remote(Address::parse(&server.dav())?)
    .open("take")
    .await?;
  let stats = server.stats();
  stats.delay_ms.store(50, SeqCst);
  let many = |n| futures_util::future::try_join_all((0..n).map(|i| file.read_at(i, 1)));
  assert_eq!(many(40).await?.len(), 40);
  assert!((2..=16).contains(&stats.peak.load(SeqCst)));
  stats.delay_ms.store(500, SeqCst);
  assert!(
    tokio::time::timeout(Duration::from_millis(80), many(24))
      .await
      .is_err()
  );
  stats.delay_ms.store(0, SeqCst);
  assert_eq!(
    tokio::time::timeout(Duration::from_secs(2), many(24))
      .await??
      .len(),
    24
  );
  Ok(())
}
