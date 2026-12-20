use crate::{MediaRoot, Video};
use anyhow::{Result, ensure};
use review_core::{Id, Object, Project, SoundRegion, Time};
use std::ops::Range;

pub const SAMPLE_RATE: u32 = 48_000;

struct Track {
  range: Range<u64>,
  offset: u64,
  gain: f32,
  reader: Video,
  first: u64,
  samples: Vec<[f32; 2]>,
}

pub struct Mixer {
  tracks: Vec<Track>,
}

impl Mixer {
  pub fn new(root: &MediaRoot, project: &Project, sequence: &Id) -> Result<Self> {
    Self::from_regions(root, project, project.sound_regions(sequence)?)
  }

  pub fn source(root: &MediaRoot, project: &Project, source: &Id) -> Result<Self> {
    Self::from_regions(root, project, project.source_sound(source)?)
  }

  fn from_regions(
    root: &MediaRoot,
    project: &Project,
    regions: impl IntoIterator<Item = SoundRegion>,
  ) -> Result<Self> {
    let mut tracks = vec![];
    for region in regions {
      let Object::Media(media) = &project.get(&region.source.media)?.object else {
        anyhow::bail!("expected an audio source")
      };
      let root = root.select(media.folder.as_ref());
      if media.identity.is_some() {
        root.verify(media, &media.path, false)?;
      }
      let path = root.resolve(&media.path)?;
      let start = region.span.start.units_ceil(SAMPLE_RATE)?;
      let end = region.span.end()?.units_ceil(SAMPLE_RATE)?;
      let first = Time::new(start, SAMPLE_RATE)?.minus(region.span.start)?;
      let offset = region.source.at.plus(first)?.units_floor(SAMPLE_RATE)?;
      tracks.push(Track {
        range: start..end,
        offset,
        gain: region.gain as f32,
        reader: Video::open(&path)?,
        first: 0,
        samples: Vec::new(),
      });
    }
    Ok(Self { tracks })
  }

  pub fn active(&self) -> bool {
    !self.tracks.is_empty()
  }

  /// Both preview and export request absolute output sample positions.
  pub fn render(&mut self, range: Range<u64>) -> Result<Vec<[f32; 2]>> {
    ensure!(
      range.start <= range.end && range.end - range.start <= u64::from(SAMPLE_RATE) * 5,
      "unsupported audio block size"
    );
    let mut mix = vec![[0.0f32; 2]; (range.end - range.start) as usize];
    for track in &mut self.tracks {
      let start = track.range.start.max(range.start);
      let end = track.range.end.min(range.end);
      if start >= end || track.gain == 0. {
        continue;
      }
      let source = track.offset + (start - track.range.start);
      let n = end - start;
      if source < track.first || source + n > track.first + track.samples.len() as u64 {
        let count = n.max(SAMPLE_RATE.into()).min(track.range.end - start);
        track.samples = track.reader.audio(source, count as u32)?;
        track.first = source;
      }
      let offset = (source - track.first) as usize;
      let dst = &mut mix[(start - range.start) as usize..(end - range.start) as usize];
      for (out, sample) in dst.iter_mut().zip(&track.samples[offset..]) {
        for channel in 0..2 {
          out[channel] += sample[channel] * track.gain;
        }
      }
    }
    for value in mix.iter_mut().flatten() {
      *value = if value.is_finite() {
        value.clamp(-1., 1.)
      } else {
        0.
      };
    }
    Ok(mix)
  }
}
