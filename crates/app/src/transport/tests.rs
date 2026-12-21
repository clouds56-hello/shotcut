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
  assert_eq!(stream.next, origin + DEVICE_AHEAD);
  stream.sink.start()?;
  stream.sink.read(&mut [[0.; 2]; 256])?;
  let at = origin + stream.sink.position()?;
  stream.fill(at)?;
  assert_eq!(at, origin + 256);
  assert_eq!(stream.meter.at(at), [1.25, 0.5]);
  assert_eq!(stream.next, origin + DEVICE_AHEAD);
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
