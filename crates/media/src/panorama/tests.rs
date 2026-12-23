use super::*;

#[test]
fn never_guess_a_pose_from_an_empty_or_malformed_packet() {
  for bad in [
    &[][..],
    &[0x1a, 1, 255],
    &[0x80; 12],
    &[0x1a, 4, 18, 2, 74, 0],
    &[0x1a, 255, 255, 255, 255, 127],
  ] {
    assert!(telemetry::attitude(bad).is_err());
    assert!(telemetry::optics(bad).is_err());
  }
}

// Tiny ISO movie tables with two non-contiguous metadata chunks. They
// contain only synthetic attitudes and intrinsics, no encoded pictures.
fn fields(values: &[u32]) -> Vec<u8> {
  values.iter().flat_map(|v| v.to_be_bytes()).collect()
}

fn atom(name: &[u8; 4], data: Vec<u8>) -> Vec<u8> {
  [fields(&[(data.len() + 8) as u32]), name.to_vec(), data].concat()
}

fn varint(mut n: usize) -> Vec<u8> {
  let mut out = vec![];
  while n > 127 {
    out.push((n as u8) | 128);
    n >>= 7;
  }
  out.push(n as u8);
  out
}

fn field(id: usize, data: Vec<u8>) -> Vec<u8> {
  [varint((id << 3) | 2), varint(data.len()), data].concat()
}

fn scalar(id: usize, n: f32) -> Vec<u8> {
  [varint((id << 3) | 5), n.to_le_bytes().to_vec()].concat()
}

fn optics() -> Vec<u8> {
  let lens = |f: f32, packed: bool| {
    let rotation = if packed {
      field(
        21,
        [1_f32, 0., 0., 0.]
          .into_iter()
          .flat_map(f32::to_le_bytes)
          .collect(),
      )
    } else {
      field(28, scalar(1, 1.))
    };
    [
      scalar(1, f),
      scalar(2, f),
      scalar(3, 50.),
      scalar(4, 50.),
      scalar(10, 100.),
      scalar(11, 100.),
      rotation,
    ]
    .concat()
  };
  field(
    2,
    field(
      6,
      [field(1, lens(25., false)), field(2, lens(30., true))].concat(),
    ),
  )
}

fn attitude(n: u32) -> Vec<u8> {
  packet(n, None)
}

fn packet(n: u32, motion: Option<Vec<u8>>) -> Vec<u8> {
  let (s, c) = ((50. + n as f32) * 0.5).to_radians().sin_cos();
  let mut pose = field(2, field(9, [scalar(1, c), scalar(3, s)].concat()));
  if let Some(samples) = motion {
    pose.extend(field(3, field(2, field(1, samples))));
  }
  field(3, pose)
}

fn sampled_attitude(n: u32, reset: bool) -> Vec<u8> {
  // A millisecond sensor clock falls on a different part of each frame.
  let start = n * 100 / 3;
  let end = (n + 1) * 100 / 3;
  let offset = if reset { 0 } else { start };
  let mut samples = [vec![8], varint(1_500_000 + offset as usize * 1000)].concat();
  for i in start..end {
    let (s, c) = (i as f32 * 0.001).sin_cos();
    let sign = if i % 2 == 0 { 1. } else { -1. };
    samples.extend(field(
      3,
      [scalar(1, sign * c), scalar(3, sign * s)].concat(),
    ));
  }
  packet(n, Some(samples))
}

const COUNT: u32 = 81;
#[derive(Default)]
struct Fixture {
  wide: bool,
  fixed: bool,
  outside: bool,
  bad_pose: Option<u32>,
  sampled: bool,
  reset: Option<u32>,
}

impl Fixture {
  fn movie(&self) -> Result<tempfile::NamedTempFile> {
    use std::io::Write;
    let mut payload = vec![];
    let mut sizes = vec![];
    let mut second = 0;
    for i in 0..COUNT {
      if i == 1 {
        payload.extend([123; 7]);
        second = 8 + payload.len() as u32;
      }
      let mut sample = if self.bad_pose == Some(i) {
        field(3, vec![])
      } else if self.sampled {
        sampled_attitude(i, self.reset == Some(i))
      } else {
        attitude(i)
      };
      if self.fixed || i == 0 {
        sample.extend(optics());
      }
      sizes.push(sample.len() as u32);
      payload.extend(sample);
    }
    let mdat = atom(b"mdat", payload);
    let offsets = if self.wide {
      // Moving the high word while keeping the low word valid must fail.
      atom(b"co64", fields(&[0, 2, self.outside as u32, 8, 0, second]))
    } else {
      atom(
        b"stco",
        fields(&[0, 2, if self.outside { 6 } else { 8 }, second]),
      )
    };
    let size = if self.fixed {
      fields(&[0, sizes[0], COUNT])
    } else {
      [fields(&[0, 0, COUNT]), fields(&sizes)].concat()
    };
    let stbl = atom(
      b"stbl",
      [
        atom(b"stsd", [fields(&[0, 1]), atom(b"djmd", vec![])].concat()),
        atom(b"stts", fields(&[0, 1, COUNT, 1])),
        atom(b"stsc", fields(&[0, 2, 1, 1, 1, 2, COUNT - 1, 1])),
        atom(b"stsz", size),
        offsets,
      ]
      .concat(),
    );
    let header = if self.wide {
      fields(&[1 << 24, 0, 0, 0, 0, 30, 0, COUNT])
    } else {
      fields(&[0, 0, 0, 30, COUNT])
    };
    let track = atom(
      b"trak",
      atom(
        b"mdia",
        [atom(b"mdhd", header), atom(b"minf", stbl)].concat(),
      ),
    );
    let mut tmp = tempfile::NamedTempFile::new()?;
    tmp.write_all(&mdat)?;
    tmp.write_all(&fields(&[1]))?;
    tmp.write_all(b"moov")?;
    tmp.write_all(&((track.len() + 16) as u64).to_be_bytes())?;
    tmp.write_all(&track)?;
    Ok(tmp)
  }
}

#[test]
fn sparse_seeks_always_pair_the_same_lenses_pose_and_level_correction() -> Result<()> {
  let step = Time::new(1, 30)?;
  let duration = step.times(COUNT.into())?;
  for wide in [false, true] {
    let tmp = Fixture {
      wide,
      fixed: wide,
      ..Default::default()
    }
    .movie()?;
    let recording = Recording::open(tmp.path(), duration)?;
    assert_eq!(recording.frame_duration(), step);
    let initial = recording.capture(Time::ZERO)?;
    assert_eq!(initial.rear.focal, [0.25; 2]);
    assert_eq!(initial.front.focal, [0.30; 2]);
    let at = step.times(39)?;
    let turn = recording.capture(at)?;
    assert!(turn.level_offset.abs() > 0.5);
    for n in [80, 1, 79, 2, 0, 60, 39] {
      let c = recording.capture(step.times(n)?)?;
      assert_eq!(c.initial, initial.current);
      assert_eq!(c.current, telemetry::attitude(&attitude(n as u32))?);
    }
    assert_eq!(recording.capture(at)?.level_offset, turn.level_offset);
    assert!(recording.capture(duration).is_err());
    assert!(recording.capture(Time::new(1, 60)?).is_err());
    assert!(Recording::open(tmp.path(), step.times(80)?).is_err());
    let invalid = Fixture {
      wide,
      outside: true,
      ..Default::default()
    }
    .movie()?;
    assert!(Recording::open(invalid.path(), duration).is_err());
  }
  Ok(())
}

#[test]
fn a_missing_pose_cannot_borrow_from_neighbours_or_poison_them() -> Result<()> {
  let movie = Fixture {
    bad_pose: Some(21),
    ..Default::default()
  }
  .movie()?;
  let recording = Recording::open(movie.path(), Time::new(COUNT.into(), 30)?)?;
  for i in [20, 22, 64, 23, 21, 20] {
    assert_eq!(recording.capture(Time::new(i, 30)?).is_ok(), i != 21);
  }
  Ok(())
}

#[test]
fn readout_uses_the_frame_clock_with_irregular_sample_counts_and_sign_flips() -> Result<()> {
  let tmp = Fixture {
    sampled: true,
    ..Default::default()
  }
  .movie()?;
  let recording = Recording::open(tmp.path(), Time::new(COUNT.into(), 30)?)?;
  let timing = review_core::PanoramaReadout {
    first_row_ms: 1.5,
    last_row_ms: 17.5,
  };
  for frame in [80, 4, 0, 7, 24, 5, 1, 2, 79, 80] {
    let t = Time::new(frame, 30)?;
    let rows = recording.readout(t, timing)?;
    for (i, q) in rows.iter().enumerate() {
      let seconds = t.as_seconds() + (1.5 + 2. * i as f64) * 0.001;
      let dot = f64::from(q[0]) * seconds.cos() + f64::from(q[2]) * seconds.sin();
      let cross = f64::from(q[0]) * seconds.sin() - f64::from(q[2]) * seconds.cos();
      assert!(
        (dot.abs() - 1.).abs() < 1e-6 && cross.abs() < 1e-6,
        "{frame} row {i}"
      );
    }
    let reversed = recording.readout(
      t,
      review_core::PanoramaReadout {
        first_row_ms: 17.5,
        last_row_ms: 1.5,
      },
    )?;
    assert!(rows.iter().eq(reversed.iter().rev()));
  }
  Ok(())
}

#[test]
fn missing_or_rewound_sensor_data_does_not_disable_an_ordinary_view() -> Result<()> {
  let timing = review_core::PanoramaReadout {
    first_row_ms: 1.,
    last_row_ms: 15.,
  };
  for sampled in [false, true] {
    let tmp = Fixture {
      sampled,
      reset: Some(10),
      ..Default::default()
    }
    .movie()?;
    let recording = Recording::open(tmp.path(), Time::new(COUNT.into(), 30)?)?;
    for frame in [9, 10, 11, 8] {
      let t = Time::new(frame, 30)?;
      assert_eq!(
        recording.readout(t, timing).is_ok(),
        sampled && !matches!(frame, 9 | 10)
      );
      recording.capture(t)?;
    }
  }
  for bad in [
    vec![],
    vec![8, 0x80],
    vec![8, 0, 26, 2, 255],
    vec![8, 0, 24, 0],
    field(3, scalar(1, 1.)),
  ] {
    assert!(telemetry::motion(&packet(0, Some(bad))).is_err());
  }
  Ok(())
}
