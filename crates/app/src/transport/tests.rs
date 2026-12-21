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

#[test]
fn audio_can_fill_early_but_cannot_run_until_the_picture_permit_arrives() -> Result<()> {
  let (tx, rx) = buffer::manual();
  let permit = Arc::new(AtomicBool::new(false));
  let mut stream = Stream::connect(27, rx, 0, START_AHEAD, true)?;
  stream.permit = Some(permit.clone());
  for i in 0..3 {
    tx.send(Ok(block(i * buffer::BLOCK))).unwrap();
  }
  for _ in 0..3 {
    assert!(stream.pulse()?.is_none());
    assert_eq!(stream.next, START_AHEAD);
    assert!(stream.start.is_none());
    assert_eq!(stream.sink.position()?, 0);
  }
  permit.store(true, Ordering::Release);
  assert!(stream.pulse()?.is_some());
  assert!(stream.start.is_some());
  Ok(())
}

#[test]
fn opening_the_silent_clock_never_bills_first_submission_or_reuses_an_old_permit() -> Result<()> {
  let temp = tempfile::tempdir()?;
  let mut t = Transport::new(MediaRoot::new(temp.path())?, true)?;
  t.muted = true;
  let at = Time::millis(250);
  let start = |t: &mut Transport| {
    t.play(
      Arc::new(Project::default()),
      Subject::Source("fixture".parse().unwrap()),
      at,
      Time::seconds(4),
      None,
    )
  };
  start(&mut t);
  let old = t.preroll.clone().unwrap();
  t.anchor = Some((at, Instant::now() - Duration::from_millis(180)));
  assert_eq!(t.position(at, true, Some(at), false), Some(at));
  assert!(t.video_buffering);
  assert_eq!(t.video_rebuffers, 0);
  assert!(t.preparing());
  t.stop();
  assert!(t.position(at, true, Some(at), true).is_none());
  start(&mut t);
  assert_eq!(t.position(at, true, Some(at), true), Some(at));
  assert!(!t.preparing());
  assert!(!old.load(Ordering::Acquire));
  start(&mut t);
  t.anchor = Some((at, Instant::now() - START_LIMIT));
  assert_eq!(t.position(at, false, None, false), Some(at));
  assert!(!t.preparing());
  assert!(!t.video_buffering);
  Ok(())
}

#[test]
fn silent_wakes_aim_at_the_real_fractional_boundary_after_layout() -> Result<()> {
  let temp = tempfile::tempdir()?;
  let mut t = Transport::new(MediaRoot::new(temp.path())?, true)?;
  let start = Time::new(31, 24)?;
  let step = Time::new(1001, 60_000)?;
  let next = start.plus(step)?;
  let tick = Instant::now();
  t.anchor = Some((start, tick));
  let first = t.wake_for(next, tick);
  assert!(first > tick + Duration::from_millis(8) && first < tick + Duration::from_millis(9));
  // Even a long draw ends at the same deadline while time remains.
  let deadline = t.wake_for(next, first);
  assert_eq!(deadline, t.wake_for(next, tick + Duration::from_millis(14)));
  assert!(deadline.duration_since(tick).as_micros().abs_diff(16683) < 2);
  let late = tick + Duration::from_millis(19);
  assert_eq!(t.wake_for(next, late), late);
  assert!(t.wake_for(Time::seconds(5), tick) <= tick + Duration::from_millis(11));
  Ok(())
}

#[test]
fn a_connected_mixer_can_wait_beyond_the_device_timeout_without_faking_a_clock() -> Result<()> {
  let (_tx, rx) = buffer::manual();
  let mut stream = Stream::connect(18, rx, 1453, 60000, true)?;
  let gate = StartPermit::default();
  stream.permit = Some(gate.clone());
  let start = Instant::now();
  assert!(stream.waiting(start).is_none());
  assert!(stream.waiting(start + Duration::from_secs(1)).is_none());
  gate.store(true, Ordering::Release);
  let mut device = device::Device::default();
  let mut timing = Timing::default();
  let first = start + Duration::from_secs(2);
  assert!(stream.waiting(first).is_none());
  for i in 0..=30 {
    let now = first + START_HINT + Duration::from_millis(200 * i);
    let beat = stream.waiting(now).unwrap();
    assert!(device.observe(&beat, &mut timing, now));
    assert!(beat.buffering && beat.rebuffers == 0);
    assert_eq!(beat.at, 1453);
    assert!(device.position(&mut timing, now).is_none());
    assert!(stream.waiting(now + Duration::from_millis(100)).is_none());
  }
  Ok(())
}

#[test]
fn a_frozen_device_cannot_keep_the_watchdog_alive_by_repeating_a_sample() -> Result<()> {
  let tmp = tempfile::tempdir()?;
  let mut t = Transport::new(MediaRoot::new(tmp.path())?, true)?;
  let (tx, rx) = mpsc::channel();
  t.rx = rx;
  let now = Instant::now();
  t.anchor = Some((Time::ZERO, now));
  t.end = Time::seconds(10);
  t.sample = Some(Time::ZERO);
  let report = || {
    tx.send(Pulse {
      key: 0,
      value: Ok(Reading {
        measured: Instant::now(),
        at: 4800,
        queued: 8192,
        peak: 0.,
        levels: [0.; 2],
        buffering: false,
        rebuffers: 0,
      }),
    })
    .unwrap()
  };
  report();
  let at = t.position(Time::ZERO, true, None, true).unwrap();
  assert_eq!(at, Time::millis(100));
  assert!(t.uses_audio());
  t.last_pulse = now - Duration::from_secs(4);
  report();
  assert!(t.position(at, true, Some(at), true).is_none());
  assert!(!t.uses_audio());
  assert!(t.warning.is_some());
  assert!(t.position(at, true, Some(at), true).unwrap() >= at);
  Ok(())
}

#[test]
fn a_reported_device_failure_outweighs_a_late_timer() -> Result<()> {
  let tmp = tempfile::tempdir()?;
  let mut t = Transport::new(MediaRoot::new(tmp.path())?, true)?;
  let (tx, rx) = mpsc::channel();
  t.rx = rx;
  let start = Instant::now() - Duration::from_secs(4);
  t.anchor = Some((Time::ZERO, start));
  t.last_pulse = start;
  t.sample = Some(Time::millis(240));
  tx.send(Pulse {
    key: t.key,
    value: Err(anyhow::anyhow!("device removed")),
  })
  .unwrap();
  assert_eq!(t.position(Time::ZERO, true, None, true), None);
  assert!(!t.uses_audio());
  assert_eq!(
    t.warning.as_deref(),
    Some("Audio unavailable · device removed")
  );
  assert_eq!(t.anchor.unwrap().0, Time::millis(240));
  Ok(())
}
