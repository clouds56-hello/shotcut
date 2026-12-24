use super::*;

fn key(at: Time, value: f64, easing: Easing) -> Key {
  Key { at, value, easing }
}

#[test]
fn sample_accurate_balance_and_envelopes_agree_with_arbitrary_seeks_and_clipping() -> Result<()> {
  let tmp = tempfile::tempdir()?;
  let base = cut(tmp.path())?;
  let root = MediaRoot::new(tmp.path())?;
  let seq = id("film");
  let mut sound = base.sequence(&seq)?.audio[0].clone();
  sound.span.start = Time::new(12001, 96000)?;
  sound.offset = Time::new(1, 96000)?;
  sound.gain = 1.;
  sound.balance = 0.5;
  sound.envelope = Envelope {
    clock: VolumeClock::Placement,
    keys: vec![
      key(Time::ZERO, 0., Easing::Smooth),
      key(Time::new(11999, 96000)?, 1., Easing::Hold),
      key(Time::new(23999, 96000)?, 0.25, Easing::Linear),
      key(Time::millis(500), 0.8, Easing::Smooth),
      key(Time::millis(750), 0., Easing::Linear),
    ]
    .into(),
  };
  let mut other = sound.clone();
  other.id = id("repeat");
  other.span.start = Time::millis(385);
  other.span.duration = Time::millis(500);
  other.offset = Time::millis(405);
  other.gain = 1.2;
  other.balance = -0.45;
  other.envelope = Envelope {
    clock: VolumeClock::Recording,
    keys: vec![
      key(Time::millis(100), 0., Easing::Smooth),
      key(Time::millis(621), 1., Easing::Linear),
      key(Time::millis(905), 0., Easing::Linear),
    ]
    .into(),
  };
  let project = base.edit(&[Edit::SetAudio {
    id: seq.clone(),
    audio: vec![other, sound],
  }])?;
  let mut mixer = Mixer::new(&root, &project, &seq)?;
  let input = Mixer::source(&root, &project, &id("tone"))?.render(0..48000)?;
  let full = mixer.render(0..48000)?;
  let mut fresh = Mixer::new(&root, &project, &seq)?;
  for range in [
    18251..42500,
    6001..6002,
    18300..24003,
    0..123,
    42480..45000,
    5999..12002,
  ] {
    let actual = fresh.render(range.clone())?;
    assert_eq!(actual.len(), (range.end - range.start) as usize);
    assert!(actual == full[range.start as usize..range.end as usize]);
  }
  for n in (0..48000).step_by(61).chain([
    6000, 6001, 11999, 12000, 12001, 17999, 18000, 18001, 42000, 42001,
  ]) {
    let at = Time::new(n, 48000)?;
    let mut expected = [0f32; 2];
    for s in project.audio(&seq, at)? {
      let original = input[s.input.at.units_floor(48000)? as usize];
      for ch in 0..2 {
        expected[ch] += original[ch] * s.channels[ch] as f32;
      }
    }
    for (a, b) in full[n as usize].into_iter().zip(expected) {
      assert!((a - b).abs() < 2e-7, "sample {n}: {a} vs {b}");
    }
  }
  let report = mixer.measure(0..48000)?;
  assert_eq!(report.placements[&id("bed")].samples, 36000);
  assert_eq!(report.output.samples, 48000);
  assert_eq!(report.before_clamp, report.output);
  let hot = project.edit(&[Edit::SetMix {
    id: seq.clone(),
    placement: id("bed"),
    gain: Some(64.),
    balance: Some(-1.),
    low_cut_hz: None,
    envelope: None,
  }])?;
  let mut limited = Mixer::new(&root, &hot, &seq)?;
  let over = limited.measure(0..18000)?;
  assert!(over.before_clamp.over[0] > 4000);
  assert_eq!(over.before_clamp.over[1], 0);
  assert_eq!(over.output.peak, [1., 0.]);
  assert_eq!(over.output.over, [0, 0]);
  Ok(())
}

#[test]
fn low_cut_is_local_to_a_trim_and_seeking_agrees_with_solo_and_taps() -> Result<()> {
  let tmp = tempfile::tempdir()?;
  let base = cut(tmp.path())?;
  let root = MediaRoot::new(tmp.path())?;
  let seq = id("film");
  let mut sound = base.sequence(&seq)?.audio[0].clone();
  sound.span.start = Time::new(12001, 96000)?;
  sound.offset = Time::new(12001, 96000)?;
  let mut other = sound.clone();
  other.id = id("copy");
  sound.low_cut_hz = 500;
  sound.balance = -0.5;
  sound.envelope = Envelope {
    clock: VolumeClock::Placement,
    keys: vec![
      key(Time::ZERO, 1., Easing::Hold),
      key(Time::millis(375), 0., Easing::Hold),
      key(Time::millis(425), 1., Easing::Hold),
    ]
    .into(),
  };
  let project = base.edit(&[Edit::SetAudio {
    id: seq.clone(),
    audio: vec![sound, other],
  }])?;
  let mut mixer = Mixer::new(&root, &project, &seq)?;
  let original = Mixer::source(&root, &project, &id("tone"))?.render(0..48000)?;
  let both = mixer.render(0..48000)?;
  let report = mixer.measure(0..48000)?;
  mixer.solo(Some(&id("copy")))?;
  let dry = mixer.render(0..48000)?;
  assert_eq!(dry[6001], original[6001].map(|s| s * 0.7));
  mixer.solo(Some(&id("bed")))?;
  let wet = mixer.render(0..48000)?;
  assert_eq!(
    report.placements[&id("bed")],
    mixer.measure(0..48000)?.placements[&id("bed")]
  );
  assert!(
    wet[..6001]
      .iter()
      .chain(&wet[42001..])
      .all(|s| *s == [0.; 2])
  );
  assert!(wet[24001..26401].iter().all(|s| *s == [0.; 2]));
  let ratio = energy(&wet[7000..23000]) / energy(&dry[7000..23000]);
  assert!((0.56..0.64).contains(&ratio), "{ratio}");
  for n in 0..48000 {
    assert_eq!(wet[n][0] * 0.5, wet[n][1]);
    for c in 0..2 {
      assert_eq!(dry[n][c] + wet[n][c], both[n][c]);
    }
  }
  let mut fresh = Mixer::new(&root, &project, &seq)?;
  fresh.solo(Some(&id("bed")))?;
  for span in [
    41999..42002,
    22500..30000,
    6001..6002,
    0..6100,
    9013..19346,
    24000..24001,
  ] {
    assert!(fresh.render(span.clone())? == wet[span.start as usize..span.end as usize]);
  }
  Ok(())
}

#[test]
fn per_channel_gain_and_silence_survive_aac_delivery() -> Result<()> {
  let tmp = tempfile::tempdir()?;
  let base = cut(tmp.path())?;
  let root = MediaRoot::new(tmp.path())?;
  let seq = id("film");
  let curve = Envelope {
    clock: VolumeClock::Placement,
    keys: vec![
      key(Time::ZERO, 1., Easing::Hold),
      key(Time::millis(200), 0.25, Easing::Hold),
      key(Time::millis(450), 0., Easing::Hold),
      key(Time::millis(650), 0.75, Easing::Hold),
    ]
    .into(),
  };
  let project = base.edit(&[Edit::SetMix {
    id: seq.clone(),
    placement: id("bed"),
    gain: Some(1.),
    balance: Some(0.5),
    low_cut_hz: None,
    envelope: Some(curve),
  }])?;
  let movie = tmp.path().join("bed.mp4");
  export(root, &project, &seq, &movie, true)?;
  let output = Command::new("ffmpeg")
    .args(["-v", "error", "-nostdin", "-i"])
    .arg(&movie)
    .args(["-vn", "-ar", "48000", "-ac", "2", "-f", "f32le", "-"])
    .output()?;
  assert!(output.status.success());
  let (frames, partial) = output.stdout.as_chunks::<8>();
  assert!(partial.is_empty());
  let decoded = frames
    .iter()
    .map(|s| {
      [
        f32::from_le_bytes(s[..4].try_into().unwrap()),
        f32::from_le_bytes(s[4..].try_into().unwrap()),
      ]
    })
    .collect::<Vec<_>>();
  let normal = energy(&decoded[8100..13300]);
  let quiet = energy(&decoded[18200..24100]);
  assert!(normal > 0.02);
  assert!((quiet / normal - 0.25).abs() < 0.03);
  let right = (decoded[8100..13300]
    .iter()
    .map(|v| v[1] * v[1])
    .sum::<f32>()
    / 5200.)
    .sqrt();
  assert!((normal / right - 0.5).abs() < 0.03);
  assert!(energy(&decoded[31200..34900]) < 0.0005);
  assert!(energy(&decoded[38700..40400]) > normal * 0.64);
  Ok(())
}
