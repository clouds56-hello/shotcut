//! A quiet, original stereo bell phrase. No external audio files are used.
use std::{
  f64::consts::TAU,
  fs::File,
  io::{BufWriter, Write},
  path::Path,
};

pub const RATE: u32 = 48_000;

pub fn write(path: &Path, samples: &[[f64; 2]], fade_frames: f64) -> std::io::Result<()> {
  let mut out = BufWriter::new(File::create(path)?);
  let bytes = samples.len() as u32 * 4;
  out.write_all(b"RIFF")?;
  out.write_all(&(bytes + 36).to_le_bytes())?;
  out.write_all(b"WAVEfmt ")?;
  for v in [16u32, 0x20001, RATE, RATE * 4, 0x100004] {
    out.write_all(&v.to_le_bytes())?;
  }
  out.write_all(b"data")?;
  out.write_all(&bytes.to_le_bytes())?;
  for (i, pair) in samples.iter().enumerate() {
    let fade = ((samples.len() - i) as f64 / fade_frames).min(1.);
    for channel in pair {
      out.write_all(&((channel * fade * 32000.) as i16).to_le_bytes())?;
    }
  }
  out.flush()
}

pub fn generate(root: &Path) -> std::io::Result<()> {
  const FRAMES: u32 = RATE * 9;
  let melody = [
    64, 71, 76, 78, 79, 76, 71, 69, 66, 71, 74, 78, 76, 71, 69, 64,
  ];
  let mut samples = vec![[0.; 2]; FRAMES as usize];
  let mut note = |start: f64, pitch: i32, pan: f64, amplitude: f64, long: bool| {
    let frequency = 440. * 2f64.powf(f64::from(pitch - 69) / 12.);
    for (i, pair) in samples
      .iter_mut()
      .skip((start * f64::from(RATE)) as usize)
      .enumerate()
    {
      let t = i as f64 / f64::from(RATE);
      if t > 4.5 {
        break;
      }
      let attack = if long { 2.5 } else { 90. };
      let slope = if long { 0.94 } else { 1.63 };
      let envelope = amplitude * (1. - (-t * attack).exp()) * (-t * slope).exp();
      let phase = TAU * t * frequency;
      let v = envelope
        * (phase.sin()
          + 0.23 * (2.001 * phase).sin()
          + 0.11 * (3.004 * phase).sin() * (-3. * t).exp());
      pair[0] += v * (1. - pan);
      pair[1] += v * (1. + pan);
    }
  };
  for (i, pitch) in melody.into_iter().enumerate() {
    let start = i as f64 * 0.5;
    let pan = if i % 2 == 0 { 0.22 } else { -0.22 };
    note(start, pitch, pan, 0.21, false);
    note(start + 0.32, pitch, -pan, 0.045, false);
  }
  for (i, root) in [40, 36, 43, 38].into_iter().enumerate() {
    for semitones in [0, 7, 12] {
      note(i as f64 * 2., root + semitones, 0., 0.16, true);
    }
  }
  write(&root.join("bells.wav"), &samples, 62000.)
}
