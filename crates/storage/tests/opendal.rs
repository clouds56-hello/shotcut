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
    assert_eq!(list[0].bytes, None);
    let children = drive.list("雪 A").await?;
    assert_eq!(children[0].name, "take #1.bin");
    assert!(!children[0].directory);
    assert_eq!(children[0].bytes, Some(data.len() as u64));
    let reader = drive.open(name).await?;
    reader.check().await?;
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
fn cancel_a_probe_or_listing_while_the_provider_withholds_its_response() -> io::Result<()> {
  for s3 in [false, true] {
    for probe in [false, true] {
      let server = Server::start()?;
      server.put("sample.png", vec![1, 2]);
      let uri = if s3 { server.s3() } else { server.dav() };
      let drive = FileSystem::remote(Address::parse(&uri)?);
      let stats = server.stats();
      let check = |current: &dyn Fn() -> bool| {
        if probe {
          drive.check_blocking_while(current)
        } else {
          drive.list_blocking_while("", current).map(drop)
        }
      };
      assert_eq!(
        check(&|| false).unwrap_err().kind(),
        io::ErrorKind::Interrupted
      );
      assert_eq!(stats.requests.load(SeqCst), 0);
      stats.hold_listings.store(true, SeqCst);
      stats.gather(2);
      let cancelled = check(&|| stats.held.load(SeqCst) == 0);
      // Retry on the same grant before releasing the request we abandoned.
      stats.hold_listings.store(false, SeqCst);
      let retry = drive.list_blocking("");
      let held = stats.held.load(SeqCst);
      stats.release();
      assert_eq!(cancelled.unwrap_err().kind(), io::ErrorKind::Interrupted);
      assert_eq!(held, 1);
      assert_eq!(retry?[0].name, "sample.png");
    }
  }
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
  input.check_blocking()?;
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
  let error = input.check_blocking().unwrap_err();
  assert!(!error.to_string().contains("127.0.0.1"));
  stats.offline.store(false, SeqCst);
  input.check_blocking()?;
  server.put("take.bin", vec![8u8; MAX_READ * 2]);
  assert!(input.check_blocking().is_err());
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
  stats.gather(2);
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

#[test]
fn cancelling_verification_drops_held_ranges_and_never_delivers_a_partial_batch() -> io::Result<()>
{
  let server = Server::start()?;
  server.put("take", vec![1u8; 256]);
  let drive = FileSystem::remote(Address::parse(&server.dav())?);
  let (member, revision) = drive.stat_blocking("take")?;
  let file = member.open_blocking(revision)?;
  let stats = server.stats();
  // Four outstanding reads cannot reach the barrier. A replay or a
  // later batch would release all responses and fail the check.
  stats.gather(5);
  let cancel = file.visit_ranges_blocking_while(
    (0..8).map(|n| (n * 32, 32)),
    || stats.active.load(SeqCst) < 4,
    |_, _| panic!("cancelled data must not reach the verifier"),
  );
  let held = stats.active.load(SeqCst);
  let requests = stats.ranges.load(SeqCst);
  stats.release();
  assert_eq!(cancel.unwrap_err().kind(), io::ErrorKind::Interrupted);
  assert_eq!((held, requests), (4, 4));
  // Let a single response take more than one cancellation interval.
  // Waiting must not restart that read.
  stats.delay_ms.store(150, SeqCst);
  let mut delivered = 0;
  file.visit_ranges_blocking_while(
    [(32, 16)],
    || true,
    |_, data| {
      delivered += data.len();
      Ok(())
    },
  )?;
  assert_eq!(delivered, 16);
  assert_eq!(stats.ranges.load(SeqCst), 5);
  Ok(())
}

#[tokio::test]
async fn ordered_ranges_overlap_network_waits_and_refuse_partial_verification() -> io::Result<()> {
  let server = Server::start()?;
  let data: Vec<u8> = (0..30000).map(|n| (n % 239) as u8).collect();
  server.put("take", data.clone());
  let file = FileSystem::remote(Address::parse(&server.dav())?)
    .open("take")
    .await?;
  let stats = server.stats();
  stats.gather(4);
  let mut seen = Vec::new();
  let offsets = [10032, 820, 28400, 415, 888, 50, 7777, 200, 181];
  file
    .visit_ranges(offsets.map(|at| (at, 271)), |offset, bytes| {
      seen.push(offset);
      let n = offset as usize;
      assert!(bytes == &data[n..n + 271]);
      Ok(())
    })
    .await?;
  assert_eq!(seen, offsets);
  assert_eq!(stats.peak.load(SeqCst), 4);
  assert_eq!(stats.ranges.load(SeqCst), offsets.len());
  for invalid in [(29990, 11), (u64::MAX, 4), (0, MAX_READ + 1)] {
    assert!(
      file
        .visit_ranges([invalid], |_, _| panic!("range should fail"))
        .await
        .is_err()
    );
  }
  stats.wrong_offset.store(true, SeqCst);
  assert!(
    file
      .visit_ranges([(1200, 35)], |_, _| panic!("wrong bytes"))
      .await
      .is_err()
  );
  Ok(())
}

#[test]
fn streaming_a_recording_prefetches_only_in_sequence_with_a_bounded_working_set() -> io::Result<()>
{
  let server = Server::start()?;
  let generated = (0..MAX_READ * 9 + 51)
    .map(|n| (n % 251) as u8)
    .collect::<Vec<_>>();
  server.put("recording", generated.clone());
  let drive = FileSystem::remote(Address::parse(&server.dav())?);
  let (member, stamp) = drive.stat_blocking("recording")?;
  let stream = member.open_blocking(stamp)?.into_stream();
  let stats = server.stats();
  let read = |at: usize| -> io::Result<()> {
    let mut out = vec![0; 256 * 1024];
    let size = stream.read_into_at(at as u64, &mut out)?;
    assert_eq!(
      size,
      (MAX_READ - at % MAX_READ)
        .min(out.len())
        .min(generated.len() - at)
    );
    assert!(out[..size] == generated[at..at + size]);
    Ok(())
  };
  read(0)?;
  assert_eq!(stats.ranges.load(SeqCst), 1);
  stats.gather(2);
  read(256 * 1024)?;
  read(2 * MAX_READ - 20)?;
  // A non-consecutive seek into the second prefetched page cannot
  // itself trigger another read-ahead window.
  read(2 * MAX_READ + 1)?;
  assert_eq!(stats.peak.load(SeqCst), 2);
  assert_eq!(stats.ranges.load(SeqCst), 3);
  read(9 * MAX_READ)?;
  read(generated.len())?;
  read(5 * MAX_READ)?;
  read(7 * MAX_READ + 12)?;
  let before = stats.ranges.load(SeqCst);
  read(0)?;
  assert!(stats.ranges.load(SeqCst) > before);
  assert_eq!(stats.largest.load(SeqCst), MAX_READ);
  server.put("recording", vec![2u8; generated.len()]);
  assert!(
    stream
      .read_into_at((6 * MAX_READ) as u64, &mut [0; 43])
      .is_err()
  );
  Ok(())
}

#[test]
fn a_queued_lookup_is_single_use_and_cannot_reuse_a_completed_response() -> io::Result<()> {
  use std::time::Instant;
  let wait = |until: &dyn Fn() -> bool| {
    let start = Instant::now();
    while !until() {
      assert!(
        start.elapsed() < Duration::from_secs(4),
        "check did not settle"
      );
      std::thread::sleep(Duration::from_millis(1));
    }
  };
  let server = Server::start()?;
  server.put("shot", vec![1u8]);
  server.put("other", vec![2u8]);
  let address = Address::parse(&server.dav())?;
  let root = FileSystem::remote(address.clone());
  let again = FileSystem::remote(address);
  let (member, stamp) = root.stat_blocking("shot")?;
  let (_, different) = root.stat_blocking("other")?;
  let gate = server.stats();
  gate.hold_listings.store(true, SeqCst);
  gate.gather(3);
  let first = root.start_remote_stat("shot", stamp)?.unwrap();
  let next = root.start_remote_stat("shot", stamp)?.unwrap();
  wait(&|| gate.held.load(SeqCst) == 2);
  assert!(first.is_pending_for(&root, "shot", stamp));
  assert!(!first.is_pending_for(&again, "shot", stamp));
  assert!(!first.is_pending_for(&root, "other", stamp));
  assert!(!first.is_pending_for(&root, "shot", different));
  gate.release();
  let (checked, current) = first.finish()?;
  assert!(member == checked && stamp == current);
  wait(&|| next.is_finished());
  server.put("shot", vec![3u8]);
  assert!(!next.is_pending_for(&root, "shot", stamp));
  assert_ne!(stamp, root.stat_blocking("shot")?.1);
  Ok(())
}

#[test]
fn only_a_stalled_lookup_starts_a_second_request_for_the_same_member() -> io::Result<()> {
  let server = Server::start()?;
  server.put("take", vec![1u8]);
  let fs = FileSystem::remote(Address::parse(&server.dav())?);
  let (member, stamp) = fs.stat_blocking("take")?;
  let stats = server.stats();
  let before = stats.requests.load(SeqCst);
  let prompt = fs.start_remote_stat("take", stamp)?.unwrap();
  let (_, checked, next) = prompt.finish_with_successor(Duration::from_secs(10))?;
  assert_eq!(checked, stamp);
  assert!(next.is_none());
  assert_eq!(stats.requests.load(SeqCst), before + 1);
  stats.hold_listings.store(true, SeqCst);
  stats.gather(2);
  let slow = fs.start_remote_stat("take", stamp)?.unwrap();
  let (first, checked, next) = slow.finish_with_successor(Duration::from_millis(4))?;
  assert!(first == member && checked == stamp);
  let (second, checked) = next.unwrap().finish()?;
  assert!(second == member && checked == stamp);
  assert_eq!(stats.requests.load(SeqCst), before + 3);
  // A stalled request can already be in flight for the next draw
  // when the current lookup discovers a replacement.
  server.put("take", vec![2u8]);
  stats.gather(2);
  let stale = fs.start_remote_stat("take", stamp)?.unwrap();
  let (_, changed, next) = stale.finish_with_successor(Duration::from_millis(4))?;
  assert!(changed != stamp && next.is_none());
  assert_eq!(stats.requests.load(SeqCst), before + 5);
  Ok(())
}
