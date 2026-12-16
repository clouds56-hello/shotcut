use super::cache::{Key, cached};
use super::process::{Pending, Process, directory, ffmpeg, local};
use super::{Music, Plan, Point, check, validate};
use crate::effects::{ClipAudio, TrackMix};
use crate::fades::FadeEnvelope;
use crate::soundtrack::{Region, VolumeCurve};
use std::collections::HashMap;
use std::fs::File;
use std::io::{BufWriter, Read, Write};
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::process::{ChildStdout, Command, Stdio};
use std::sync::atomic::AtomicBool;

const SAMPLES: usize = 48;
const RATE: u32 = 48_000;
const AUDIO_ERROR: &str = "Cannot decode the audio track.";
const WRITE_ERROR: &str = "Cannot write the soundtrack.";
type Stereo = [f32; 2];
type Block = [Stereo; SAMPLES];

mod meters;
pub(crate) use meters::{MeterPreview, MeterWindow, Peaks};

struct Voice {
  row: usize,
  gain: Stereo,
  fades: FadeEnvelope,
  samples: Block,
}

impl Voice {
  fn silent() -> Self {
    Self {
      row: usize::MAX,
      gain: [0.; 2],
      fades: FadeEnvelope::default(),
      samples: [[0.; 2]; SAMPLES],
    }
  }

  fn levels(&self, preview: Option<(usize, ClipAudio)>) -> (Stereo, FadeEnvelope) {
    match preview {
      Some((row, audio)) if row == self.row => (
        audio.stereo().map(|g| g as f32),
        audio.envelope(self.fades.start_ms, self.fades.end_ms),
      ),
      _ => (self.gain, self.fades),
    }
  }
}

struct Inputs {
  // An overlap can have two independently editable A1 placements.
  a1: [Voice; 2],
  a2: Block,
}

/// The exporter and the meters use exactly the same summing and limiting.
/// Keep the raw channels separate until here so opposite phases can cancel.
struct Bus<'a> {
  a1: f32,
  main: f32,
  music: Option<(Region, &'a VolumeCurve)>,
  level: u8,
  preview: Option<(usize, ClipAudio)>,
}

impl<'a> Bus<'a> {
  fn new(settings: TrackMix, music: Option<&'a Music>, level: u8) -> Self {
    Self {
      a1: if music.is_some_and(|m| m.solo) {
        0.
      } else {
        settings.a1.amplitude() as f32
      },
      main: settings.main.amplitude() as f32,
      music: music.and_then(|m| Some((m.region?, &m.curve))),
      level,
      preview: None,
    }
  }

  fn samples(&self, input: &Inputs, time: u64, mut sample: impl FnMut(usize, f32, f32, f32, i16)) {
    let levels = input.a1.each_ref().map(|voice| voice.levels(self.preview));
    for i in 0..SAMPLES {
      let t = time as f64 + i as f64 / SAMPLES as f64;
      let gains = levels.map(|(gain, fades)| {
        if fades.active() {
          let multiplier = fades.gain(t) as f32;
          gain.map(|v| v * multiplier)
        } else {
          gain
        }
      });
      let gain = self.music.map_or(0., |(region, curve)| {
        region.levels(curve, self.level, t).1 as f32
      });
      for ch in 0..2 {
        let a1 = (input.a1[0].samples[i][ch] * gains[0][ch]
          + input.a1[1].samples[i][ch] * gains[1][ch])
          * self.a1;
        let a2 = input.a2[i][ch] * gain;
        let main = (a1 + a2) * self.main;
        sample(i * 2 + ch, a1, a2, main, limited(main));
      }
    }
  }
}

/// Write one stereo 16-bit WAV, with the first sample at range.start.
pub fn audio(
  plan: &Plan,
  range: Range<u64>,
  output: &Path,
  cancel: &AtomicBool,
) -> Result<(), String> {
  validate(plan, &range)?;
  check(cancel)?;
  let pending = Pending::new(output)?;
  let mut file = BufWriter::new(File::create_new(&pending.path).map_err(|_| WRITE_ERROR)?);
  let header = wav_header(range.end - range.start)?;
  file.write_all(&header).map_err(|_| WRITE_ERROR)?;
  let mut mixer = Mixer::new(plan, &range, cancel)?;
  let bus = Bus::new(
    plan.recipe.mixer,
    plan.music.as_ref(),
    plan.music.as_ref().map_or(0, |m| m.level),
  );
  for time in range {
    check(cancel)?;
    let block = mixer.block(time, cancel)?;
    let mut bytes = [0; SAMPLES * 4];
    bus.samples(&block, time, |index, _, _, _, value| {
      bytes[index * 2..index * 2 + 2].copy_from_slice(&value.to_le_bytes());
    });
    file.write_all(&bytes).map_err(|_| WRITE_ERROR)?;
  }
  file.flush().map_err(|_| WRITE_ERROR)?;
  drop(file);
  pending.publish(output, cancel)
}

pub fn cached_audio(
  plan: &Plan,
  range: Range<u64>,
  cache_dir: &Path,
  cancel: &AtomicBool,
) -> Result<PathBuf, String> {
  validate(plan, &range)?;
  check(cancel)?;
  let mut key = Key::new("audio-7");
  key.add(&(&range, &plan.timeline, plan.recipe.mixer))?;
  if let Some(track) = &plan.music {
    key.add(&(track.level, track.region, track.solo, &track.curve))?;
    if track.audio_start(&range).is_some() {
      key.media(&track.path)?;
    }
  }
  if source_active(plan) {
    // A library preview may cover a single clip. Missing media elsewhere
    // on the tape should never stop that interval from playing.
    let first = plan.timeline.sample(range.start as f64).first.row;
    let end = plan.timeline.sample((range.end - 1) as f64);
    for row in first..=end.second.unwrap_or(end.first).row {
      let shot = plan.shot(row)?;
      let gain = clip_gain(plan, shot);
      let fades = plan.recipe.audio(&shot.id).fades(&plan.timeline, row);
      key.add(&(&shot.source, gain, fades))?;
      if gain != [0.; 2] {
        key.media(&shot.path)?;
      }
    }
  }
  let cache = directory(cache_dir)?;
  let path = cache.join(format!("{}.wav", key.finish()));
  cached(&path, cancel, || super::audio(plan, range, &path, cancel))?;
  Ok(path)
}

fn wav_header(ms: u64) -> Result<Vec<u8>, String> {
  let bytes =
    ms.checked_mul(SAMPLES as u64 * 4)
      .filter(|size| *size <= u64::from(u32::MAX - 36))
      .ok_or("The soundtrack exceeds the WAV size limit. Render a shorter interval.")? as u32;
  let mut data = b"RIFF".to_vec();
  data.extend((bytes + 36).to_le_bytes());
  data.extend(b"WAVEfmt ");
  data.extend(16u32.to_le_bytes());
  data.extend(1u16.to_le_bytes()); // PCM
  data.extend(2u16.to_le_bytes());
  data.extend(RATE.to_le_bytes());
  data.extend((RATE * 4).to_le_bytes());
  data.extend(4u16.to_le_bytes());
  data.extend(16u16.to_le_bytes());
  data.extend(b"data");
  data.extend(bytes.to_le_bytes());
  Ok(data)
}

fn limited(x: f32) -> i16 {
  // Smooth knee above -0.45 dBFS, unity gain below it.
  let value = if x.abs() > 0.95 {
    (0.95 + 0.05 * ((x.abs() - 0.95) / 0.05).tanh()).copysign(x)
  } else {
    x
  };
  (value * i16::MAX as f32).round() as i16
}

fn source_active(plan: &Plan) -> bool {
  !plan.recipe.mixer.a1.muted && !plan.music.as_ref().is_some_and(|m| m.solo)
}

fn clip_gain(plan: &Plan, shot: &super::Shot) -> Stereo {
  if !shot.audio || shot.still {
    [0.; 2]
  } else {
    plan.recipe.audio(&shot.id).stereo().map(|g| g as f32)
  }
}

struct Mixer<'a> {
  plan: &'a Plan,
  gains: Vec<(Stereo, FadeEnvelope)>,
  music: Option<Track>,
  rows: HashMap<usize, Option<Track>>,
  available: HashMap<&'a Path, bool>,
}

impl super::Music {
  fn audio_start(&self, range: &Range<u64>) -> Option<u64> {
    let region = self.region?;
    let first = range.start.max(region.tape_in_ms);
    if self.level == 0 || first >= range.end {
      return None;
    }
    region.source_at(first)
  }
}

impl<'a> Mixer<'a> {
  fn new(plan: &'a Plan, range: &Range<u64>, cancel: &AtomicBool) -> Result<Self, String> {
    let music = if let Some(m) = &plan.music
      && let Some(first) = m.audio_start(range)
    {
      check(cancel)?;
      Some(Track::open(&m.path, first)?)
    } else {
      None
    };
    Ok(Self {
      plan,
      gains: plan
        .shots
        .iter()
        .zip(plan.timeline.output_ranges())
        .map(|(shot, span)| {
          (
            clip_gain(plan, shot),
            plan.recipe.audio(&shot.id).envelope(span.start, span.end),
          )
        })
        .collect(),
      music,
      rows: HashMap::new(),
      available: HashMap::new(),
    })
  }

  fn block(&mut self, t: u64, cancel: &AtomicBool) -> Result<Inputs, String> {
    let mut block = Inputs {
      a1: [Voice::silent(), Voice::silent()],
      a2: [[0.; 2]; SAMPLES],
    };
    if source_active(self.plan) {
      let a = self.plan.timeline.sample(t as f64);
      let b = self
        .plan
        .timeline
        .sample(t as f64 + (SAMPLES - 1) as f64 / SAMPLES as f64);
      self
        .rows
        .retain(|&row, _| row == a.first.row || a.second.is_some_and(|p| p.row == row));
      self.layer(
        &mut block.a1[0],
        a.first,
        b.first,
        (1. - a.progress, 1. - b.progress),
        cancel,
      )?;
      if let (Some(first), Some(last)) = (a.second, b.second) {
        self.layer(
          &mut block.a1[1],
          first,
          last,
          (a.progress, b.progress),
          cancel,
        )?;
      }
    }
    if let (Some(m), Some(track)) = (&self.plan.music, &mut self.music)
      && let Some(region) = m.region
      && let Some(ms) = region.source_at(t)
    {
      let start = ms as f64 * SAMPLES as f64;
      track.mix(
        &mut block.a2,
        start,
        start + (SAMPLES - 1) as f64,
        |_| 1.,
        cancel,
      )?;
    }
    Ok(block)
  }

  fn layer(
    &mut self,
    voice: &mut Voice,
    first: Point,
    last: Point,
    gain: (f64, f64),
    cancel: &AtomicBool,
  ) -> Result<(), String> {
    if first.frozen {
      return Ok(());
    }
    let shot = self.plan.shot(first.row)?;
    voice.row = first.row;
    (voice.gain, voice.fades) = self.gains[first.row];
    if voice.gain == [0.; 2] {
      return Ok(());
    }
    if let std::collections::hash_map::Entry::Vacant(slot) = self.rows.entry(first.row) {
      let path = shot.path.as_path();
      let has_audio = if let Some(&yes) = self.available.get(path) {
        yes
      } else {
        let yes = has_audio(path)?;
        self.available.insert(path, yes);
        yes
      };
      slot.insert(if has_audio {
        Some(Track::open(path, first.source_ms.floor() as u64)?)
      } else {
        None
      });
    }
    if let Some(Some(track)) = self.rows.get_mut(&first.row) {
      track.mix(
        &mut voice.samples,
        first.source_ms * SAMPLES as f64,
        last.source_ms * SAMPLES as f64,
        |u| gain.0 + u * (gain.1 - gain.0),
        cancel,
      )?;
    }
    Ok(())
  }
}

fn has_audio(path: &Path) -> Result<bool, String> {
  let result = Command::new("ffprobe")
    .args([
      "-v",
      "quiet",
      "-select_streams",
      "a:0",
      "-show_entries",
      "stream=index",
    ])
    .args(["-of", "csv=p=0", "-protocol_whitelist", "file", "-i"])
    .arg(local(path)?)
    .stdin(Stdio::null())
    .output()
    .map_err(|_| "Cannot start ffprobe. Check the local installation.")?;
  if !result.status.success() {
    return Err("Cannot inspect source audio.".into());
  }
  Ok(!result.stdout.is_empty())
}

/// A forward-only PCM window. At most two source windows and one music window
/// are live even when the sequence or the original recording is very long.
struct Track {
  process: Process,
  pipe: ChildStdout,
  base: u64,
  samples: Vec<Stereo>,
  ended: bool,
}

impl Track {
  fn open(path: &Path, ms: u64) -> Result<Self, String> {
    let mut command = ffmpeg();
    command
      .args(["-ss", &format!("{}.{:03}", ms / 1000, ms % 1000)])
      .args(["-protocol_whitelist", "file", "-i"])
      .arg(local(path)?)
      .args([
        "-map",
        "0:a:0",
        "-vn",
        "-sn",
        "-ac",
        "2",
        "-af",
        "aresample=48000:first_pts=0",
      ])
      .args(["-ar", "48000", "-f", "f32le", "pipe:1"])
      .stdout(Stdio::piped());
    let mut process = Process::start(&mut command)?;
    let pipe = process.0.stdout.take().unwrap();
    Ok(Self {
      process,
      pipe,
      base: ms.saturating_mul(SAMPLES as u64),
      samples: Vec::with_capacity(4097),
      ended: false,
    })
  }

  fn refill(&mut self, cancel: &AtomicBool) -> Result<(), String> {
    check(cancel)?;
    let skip = self.samples.len().saturating_sub(1);
    self.samples.drain(..skip);
    self.base += skip as u64;
    let mut buffer = [0u8; 4096 * 8];
    let mut used = 0;
    while used < buffer.len() {
      let count = self
        .pipe
        .read(&mut buffer[used..])
        .map_err(|_| AUDIO_ERROR)?;
      if count == 0 {
        self.process.finish(cancel, AUDIO_ERROR)?;
        self.ended = true;
        break;
      }
      used += count;
    }
    for pair in buffer[..used].as_chunks::<8>().0 {
      self.samples.push([
        f32::from_le_bytes(pair[..4].try_into().unwrap()),
        f32::from_le_bytes(pair[4..].try_into().unwrap()),
      ]);
    }
    Ok(())
  }

  fn mix(
    &mut self,
    block: &mut Block,
    start: f64,
    end: f64,
    gain: impl Fn(f64) -> f64,
    cancel: &AtomicBool,
  ) -> Result<(), String> {
    for (i, out) in block.iter_mut().enumerate() {
      let u = i as f64 / (SAMPLES - 1) as f64;
      let pos = start + (end - start) * u;
      let index = pos.floor() as u64;
      while !self.ended
        && index.saturating_sub(self.base).saturating_add(1) >= self.samples.len() as u64
      {
        self.refill(cancel)?;
      }
      let offset = index.saturating_sub(self.base) as usize;
      let Some(a) = self.samples.get(offset) else {
        break;
      };
      let b = self.samples.get(offset + 1).unwrap_or(a);
      let level = gain(u) as f32;
      for channel in 0..2 {
        out[channel] += (a[channel] + (b[channel] - a[channel]) * pos.fract() as f32) * level;
      }
    }
    Ok(())
  }
}
