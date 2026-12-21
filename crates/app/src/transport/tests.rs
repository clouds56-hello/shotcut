//! Only the manual sink is opened. Control both sides of the channel so a
//! slow or disconnected producer is reproducible without sleeping.
use super::*;
use buffer::Block;

fn block(at: u64) -> Block {
  Block {
    at,
    mix: vec![[0.25, -0.5]; buffer::BLOCK as usize],
    meter: vec![[1.25, -0.5]; buffer::BLOCK as usize],
  }
}

#[test]
fn a_delayed_read_does_not_block_a_queued_player_or_leak_into_the_next_seek() -> Result<()> {
  let (producer, rx) = buffer::manual();
  let origin = 1253;
  let end = origin + u64::from(SAMPLE_RATE);
  let mut stream = Stream::connect(17, rx, origin, end, true)?;
  assert!(stream.pulse()?.is_none());
  for i in 0..3 {
    producer
      .send(Ok(block(origin + i * buffer::BLOCK)))
      .unwrap();
  }
  // Leave the producer connected, with the next block deliberately absent.
  stream.fill(origin)?;
  assert_eq!(stream.meter.at(origin), [0., 0.]);
  assert_eq!(stream.next, origin + START_AHEAD);
  stream.sink.start()?;
  stream.start = Some(Instant::now());
  stream.sink.read(&mut [[0.; 2]; 256])?;
  let at = origin + stream.sink.position()?;
  stream.fill(at)?;
  assert_eq!(at, origin + 256);
  assert_eq!(stream.meter.at(at), [1.25, 0.5]);
  assert_eq!(stream.next, origin + START_AHEAD);
  let next = stream.next;
  producer.send(Ok(block(next))).unwrap();
  stream.fill(at)?;
  assert_eq!(stream.next, next + buffer::BLOCK);
  drop(stream);
  let (_fresh, rx) = buffer::manual();
  let mut second = Stream::connect(18, rx, 7, end, true)?;
  assert!(producer.send(Ok(block(next + buffer::BLOCK))).is_err());
  assert!(second.pulse()?.is_none());
  assert_eq!(second.next, 7);
  Ok(())
}

#[test]
fn an_early_disconnect_or_misaligned_block_cannot_become_silence() -> Result<()> {
  let (tx, rx) = buffer::manual();
  let mut stream = Stream::connect(4, rx, 544, 16640, true)?;
  tx.send(Ok(block(543))).unwrap();
  assert!(
    stream
      .fill(544)
      .unwrap_err()
      .to_string()
      .contains("out of order")
  );
  assert_eq!(stream.next, 544);
  drop(tx);
  assert!(
    stream
      .fill(544)
      .unwrap_err()
      .to_string()
      .contains("decoder ended")
  );
  Ok(())
}

#[test]
fn ending_between_sample_boundaries_never_starts_an_empty_player() -> Result<()> {
  let (_tx, rx) = buffer::manual();
  let mut stream = Stream::connect(11, rx, 300, 300, true)?;
  assert_eq!(stream.pulse()?.unwrap().at, 300);
  assert!(stream.start.is_none());
  Ok(())
}

#[test]
fn starving_an_active_stream_keeps_its_exact_cursor_and_resumes_a_short_tail() -> Result<()> {
  for device_clock in [false, true] {
    let (producer, rx) = buffer::manual();
    let origin = 1337;
    let boundary = origin + START_AHEAD;
    let tail = 1217;
    let end = boundary + tail;
    let mut stream = Stream::connect(38, rx, origin, end, true)?;
    for i in 0..3 {
      producer
        .send(Ok(block(origin + i * buffer::BLOCK)))
        .unwrap();
    }
    stream.fill(origin)?;
    stream.sink.start()?;
    stream.start = Some(Instant::now() - Duration::from_secs(1));
    if device_clock {
      // Exercise live device scheduling with the manual sink acting as a
      // hardware cursor. No output device is opened during this test.
      stream.manual = false;
      for _ in 0..3 {
        stream.sink.read(&mut [[0.; 2]; buffer::BLOCK as usize])?;
      }
    } else {
      stream.sink.read(&mut [[0.; 2]; 347])?;
    }
    let gap = stream.pulse()?.unwrap();
    assert!(gap.buffering);
    assert_eq!(gap.at, boundary);
    assert_eq!(gap.levels, [0.; 2]);
    assert_eq!(gap.rebuffers, 1);
    assert_eq!(gap.queued, 0);
    assert_eq!(stream.sink.position()?, 0);
    assert!(stream.pulse()?.is_none());
    assert_eq!(stream.next, boundary);
    producer
      .send(Ok(Block {
        at: boundary,
        mix: vec![[-0.75, 0.125]; tail as usize],
        meter: vec![[-0.75, 0.125]; tail as usize],
      }))
      .unwrap();
    drop(producer);
    let resumed = stream.pulse()?.unwrap();
    assert!(!resumed.buffering);
    assert_eq!(resumed.rebuffers, 1);
    assert_eq!(resumed.at + resumed.queued, end);
    assert_eq!(stream.key, 38);
    let mut remaining = vec![[0.; 2]; resumed.queued as usize];
    if !remaining.is_empty() {
      stream.sink.read(&mut remaining)?;
    }
    for [l, r] in remaining {
      assert!((l + 0.75).abs() < 0.0001 && (r - 0.125).abs() < 0.0001);
    }
    let final_reading = stream.pulse()?.unwrap();
    assert_eq!(final_reading.at, end);
    assert_eq!(final_reading.levels, [0.75, 0.125]);
    assert_eq!(final_reading.queued, 0);
    assert!(!final_reading.buffering);
  }
  Ok(())
}

#[test]
fn restart_waits_for_the_reserve_and_keeps_a_real_decoder_failure() -> Result<()> {
  let (tx, rx) = buffer::manual();
  let mut stream = Stream::connect(77, rx, 0, u64::from(SAMPLE_RATE) * 3, true)?;
  for i in 0..3 {
    tx.send(Ok(block(i * buffer::BLOCK))).unwrap();
  }
  stream.fill(0)?;
  stream.sink.start()?;
  stream.start = Some(Instant::now() - Duration::from_secs(2));
  let stopped = stream.pulse()?.unwrap();
  assert!(stopped.buffering);
  assert_eq!(stopped.at, START_AHEAD);
  for i in 3..5 {
    tx.send(Ok(block(i * buffer::BLOCK))).unwrap();
    assert!(stream.pulse()?.is_none());
    assert_eq!(stream.origin, stopped.at);
    assert!(stream.start.is_none());
  }
  tx.send(Err(anyhow::anyhow!("recording unavailable")))
    .unwrap();
  assert_eq!(
    stream.pulse().err().unwrap().to_string(),
    "recording unavailable"
  );
  Ok(())
}
