//! Separate authentication, per-frame identity checks and positioned I/O
//! from the decoder and graphics workload. The fixture is always local.
use review_storage::{Address, FileSystem, MAX_READ, Service};
use std::{
  io::{self, Write},
  time::{Duration, Instant},
};

fn measure(label: &str, size: usize, start: Instant) {
  eprintln!(
    "{label} {:.2} MiB/s",
    size as f64 / 1048576. / start.elapsed().as_secs_f64()
  );
}

fn distribution(name: &str, data: &mut [Duration]) {
  data.sort_unstable();
  let at = |p: usize| data[(data.len() * p).div_ceil(100) - 1].as_secs_f64() * 1000.;
  eprintln!(
    "{name} ms p50 {:.2} p95 {:.2} max {:.2}",
    at(50),
    at(95),
    at(100)
  );
}

#[test]
#[ignore = "requires a generated loopback share with a private account"]
fn measure_loopback_reads() -> io::Result<()> {
  let base = Address::parse(&std::env::var("CLIP_REVIEW_TEST_SHARE").expect("set a test share"))?;
  assert!(base.is_loopback() && matches!(base.service(), Service::Smb | Service::Sftp));
  let source = tempfile::Builder::new().prefix("generated-").tempdir_in(
    std::env::var_os("CLIP_REVIEW_TEST_SOURCE").expect("Set the local side of the fixture"),
  )?;
  let segment = source.path().file_name().unwrap().to_str().unwrap();
  let drive = FileSystem::remote(Address::parse(&format!("{}/{segment}", base.as_str()))?);
  const PAGES: usize = 32;
  let count = PAGES * MAX_READ;
  let name = "input.bin";
  let mut file = std::fs::File::create(source.path().join(name))?;
  for n in 0..PAGES {
    file.write_all(&vec![n as u8; MAX_READ])?;
  }
  drop(file);
  let start = Instant::now();
  drive.check_blocking()?;
  eprintln!(
    "Login and probe {:.2} ms",
    start.elapsed().as_secs_f64() * 1000.
  );
  let (path, stamp) = drive.stat_blocking(name)?;
  let file = path.open_blocking(stamp)?;
  let mut times = vec![];
  for _ in 0..32 {
    let start = Instant::now();
    assert_eq!(path.stat_blocking()?, stamp);
    times.push(start.elapsed());
  }
  distribution("Name lookup", &mut times);
  let start = Instant::now();
  let mut offset = 0;
  file.visit_ranges_blocking(
    (0..PAGES).map(|n| ((n * MAX_READ) as u64, MAX_READ)),
    |at, data| {
      assert_eq!(at as usize, offset);
      assert!(data.iter().all(|&byte| byte as usize == offset / MAX_READ));
      offset += data.len();
      Ok(())
    },
  )?;
  assert_eq!(offset, count);
  measure("Verification", count, start);
  let stream = file.into_stream();
  let mut out = vec![0u8; 256 * 1024];
  for check in [false, true] {
    times.clear();
    let whole = Instant::now();
    let mut offset = 0;
    while offset < count {
      let start = Instant::now();
      let pending = if check {
        drive.start_remote_stat(name, stamp)?
      } else {
        None
      };
      let len = stream.read_into_at(offset as u64, &mut out)?;
      if let Some((_, pending)) = pending {
        assert_eq!(pending.finish()?, stamp);
      }
      times.push(start.elapsed());
      assert!(
        len > 0
          && out[..len]
            .iter()
            .all(|&byte| byte as usize == offset / MAX_READ)
      );
      offset += len;
    }
    let label = if check {
      "Playback with lookup"
    } else {
      "Playback"
    };
    measure(label, count, whole);
    distribution(label, &mut times);
  }
  Ok(())
}
