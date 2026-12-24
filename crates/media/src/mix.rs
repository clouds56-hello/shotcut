//! Bounded, deterministic stereo mixing for playback, inspection and export.
mod gain;
mod low_cut;
mod pool;
mod report;
use crate::{MediaRoot, Video};
use anyhow::{Context, Result, ensure};
pub use report::{LevelsReport, MixReport};
use review_core::{Id, Object, Project, SoundIndex, SoundRegion, Time};
use std::ops::Range;

pub const SAMPLE_RATE: u32 = 48_000;

struct Track {
  id: Id,
  media: Id,
  range: Range<u64>,
  offset: u64,
  levels: gain::Levels,
  low_cut: Option<low_cut::LowCut>,
  silent: bool,
}

/// All taps describe the same output sample clock. Placements include
/// the low cut, balance, volume and fader gain. The mix is clamped only at the end.
#[derive(Clone, Copy)]
pub enum Tap<'a> {
  Placement(&'a Id),
  BeforeClamp,
  Output,
}

pub struct Mixer {
  tracks: Vec<Track>,
  index: SoundIndex,
  active: Vec<usize>,
  solo: Option<usize>,
  pool: pool::Pool,
  scratch: Vec<[f32; 2]>,
  context: Vec<[f32; 2]>,
}
impl Mixer {
  pub fn new(root: &MediaRoot, project: &Project, sequence: &Id) -> Result<Self> {
    Self::from_regions(
      root,
      project,
      project.sound_regions(sequence)?,
      project.sound_index(sequence)?.clone(),
    )
  }

  pub fn source(root: &MediaRoot, project: &Project, source: &Id) -> Result<Self> {
    let region = project.source_sound(source)?;
    let index = SoundIndex::new(region.iter().map(|r| r.span))?;
    Self::from_regions(root, project, region, index)
  }

  fn from_regions(
    root: &MediaRoot,
    project: &Project,
    regions: impl IntoIterator<Item = SoundRegion>,
    index: SoundIndex,
  ) -> Result<Self> {
    let mut pool = pool::Pool::new(root);
    let mut tracks = vec![];
    for region in regions {
      let Object::Media(media) = &project.get(&region.source.media)?.object else {
        anyhow::bail!("expected an audio source")
      };
      pool.register(&region.source.media, media);
      let start = region.span.start.units_ceil(SAMPLE_RATE)?;
      let end = region.span.end()?.units_ceil(SAMPLE_RATE)?;
      let first = Time::new(start, SAMPLE_RATE)?.sample_since(region.span.start)?;
      let offset = region
        .source
        .at
        .sample_plus(first)?
        .units_floor(SAMPLE_RATE)?;
      ensure!(
        offset
          .checked_add(end - start)
          .is_some_and(|last| last <= i64::MAX as u64 - u64::from(SAMPLE_RATE)),
        "audio source range is too long"
      );
      tracks.push(Track {
        levels: gain::Levels::new(&region)?,
        low_cut: low_cut::LowCut::new(region.low_cut_hz),
        silent: region.gain == 0.
          || (!region.envelope.is_empty() && region.envelope.keys.iter().all(|k| k.value == 0.)),
        id: region.placement,
        media: region.source.media,
        range: start..end,
        offset,
      });
    }
    Ok(Self {
      tracks,
      index,
      pool,
      active: vec![],
      solo: None,
      scratch: vec![],
      context: vec![],
    })
  }

  /// Temporarily audition one placement. Filtering is local to this
  /// mixer and cannot affect another player or an export.
  pub fn solo(&mut self, id: Option<&Id>) -> Result<()> {
    self.solo = id
      .map(|id| {
        self
          .tracks
          .iter()
          .position(|s| &s.id == id)
          .context("unknown sound placement")
      })
      .transpose()?;
    Ok(())
  }

  pub fn active(&self) -> bool {
    !self.tracks.is_empty()
  }

  pub fn render(&mut self, range: Range<u64>) -> Result<Vec<[f32; 2]>> {
    self.render_tapped(range, |_, _, _| {})
  }

  pub fn render_tapped(
    &mut self,
    range: Range<u64>,
    mut tap: impl FnMut(Tap<'_>, u64, &[[f32; 2]]),
  ) -> Result<Vec<[f32; 2]>> {
    ensure!(
      range.start <= range.end && range.end - range.start <= u64::from(SAMPLE_RATE) * 5,
      "unsupported audio block size"
    );
    let mut mix = vec![[0.; 2]; (range.end - range.start) as usize];
    self.index.during(
      Time::new(range.start, SAMPLE_RATE)?..Time::new(range.end, SAMPLE_RATE)?,
      &mut self.active,
    );
    for &i in &self.active {
      if self.solo.is_some_and(|s| i != s) {
        continue;
      }
      let track = &self.tracks[i];
      let start = track.range.start.max(range.start);
      let end = track.range.end.min(range.end);
      if start >= end {
        continue;
      }
      let source = track.offset + (start - track.range.start);
      self.scratch.resize((end - start) as usize, [0.; 2]);
      if track.silent {
        self.scratch.fill([0.; 2]);
      } else {
        // Fetch context inside this trim only. Windows in the decoder pool
        // stay aligned to the source even if a seek crosses a window edge.
        let (samples, before) = if let Some(filter) = &track.low_cut {
          let before = filter.radius().min(start - track.range.start);
          let after = filter.radius().min(track.range.end - end);
          self
            .context
            .resize(self.scratch.len() + (before + after) as usize, [0.; 2]);
          (&mut self.context, before)
        } else {
          (&mut self.scratch, 0)
        };
        self
          .pool
          .fill(&track.media, source - before, samples)
          .with_context(|| format!("audio placement '{}' from '{}'", track.id, track.media))?;
        if let Some(filter) = &track.low_cut {
          filter.process(&self.context, before as usize, &mut self.scratch);
        }
        track.levels.process(start, &mut self.scratch);
      }
      tap(Tap::Placement(&track.id), start, &self.scratch);
      let dst = &mut mix[(start - range.start) as usize..(end - range.start) as usize];
      for (out, sample) in dst.iter_mut().zip(&self.scratch) {
        out[0] += sample[0];
        out[1] += sample[1];
      }
    }
    tap(Tap::BeforeClamp, range.start, &mix);
    for v in mix.iter_mut().flatten() {
      *v = if v.is_finite() { v.clamp(-1., 1.) } else { 0. };
    }
    tap(Tap::Output, range.start, &mix);
    Ok(mix)
  }
}
