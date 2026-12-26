//! Picture inputs and camera controls of the placements in one sequence.
//! The reader can filter long cuts without evaluating a single picture.
use crate::{Cut, Error, Id, Project, Projection, SourceType, Stage};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ShotFeature {
  #[serde(rename = "scene_3d")]
  Scene3D,
  MultipleZ,
  Perspective,
  Lens,
  Video,
  Frames,
  Artwork,
}

impl ShotFeature {
  pub const ALL: [Self; 7] = [
    Self::Scene3D,
    Self::MultipleZ,
    Self::Perspective,
    Self::Lens,
    Self::Video,
    Self::Frames,
    Self::Artwork,
  ];

  pub fn matches(self, setup: &ShotSetup) -> bool {
    match self {
      Self::Scene3D => setup.scene.is_some_and(|s| s.spatial),
      Self::MultipleZ => setup.scene.is_some_and(|s| s.z_levels > 1),
      Self::Perspective => setup.perspective,
      Self::Lens => setup.lens,
      Self::Video => setup.inputs.is_some_and(|inputs| inputs.video > 0),
      Self::Frames => setup.inputs.is_some_and(|inputs| inputs.frames > 0),
      Self::Artwork => setup.inputs.is_some_and(PictureCounts::artwork_only),
    }
  }
}

/// Count all authored root layers, including hidden and time-limited
/// ones. A rig, animated transform or observer can change what is seen.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct SceneLayout {
  pub spatial: bool,
  pub layers: usize,
  pub z_levels: usize,
  pub z_range: Option<[f64; 2]>,
}

impl SceneLayout {
  fn read(stage: &Stage, spatial: bool) -> Self {
    let mut z: Vec<f64> = stage.layers.iter().map(|l| l.transform.z).collect();
    z.sort_unstable_by(f64::total_cmp);
    z.dedup();
    Self {
      spatial,
      layers: stage.layers.len(),
      z_levels: z.len(),
      z_range: z.first().zip(z.last()).map(|(&lo, &hi)| [lo, hi]),
    }
  }
}

/// Type counts are per distinct asset ID across the entire shot.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
pub struct PictureCounts {
  pub video: usize,
  pub frames: usize,
  pub images: usize,
  pub models: usize,
  pub titles: usize,
}

impl PictureCounts {
  pub fn from_inputs(inputs: &BTreeMap<Id, SourceType>) -> Self {
    let mut counts = Self::default();
    for kind in inputs.values() {
      match kind {
        SourceType::Video => counts.video += 1,
        SourceType::Frames => counts.frames += 1,
        SourceType::Image => counts.images += 1,
        SourceType::Geometry => counts.models += 1,
        SourceType::Title => counts.titles += 1,
        _ => {}
      }
    }
    counts
  }

  pub fn artwork_only(self) -> bool {
    self.video == 0 && self.frames == 0 && self.images + self.models + self.titles > 0
  }
}

/// A lens is configured even when its entrance pupil is closed. These
/// settings alone make no prediction about the appearance of a frame.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct ShotSetup {
  pub scene: Option<SceneLayout>,
  pub perspective: bool,
  pub lens: bool,
  /// Absent when the bounded traversal cannot resolve the full selection.
  pub inputs: Option<PictureCounts>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct ShotOverview {
  setups: Vec<ShotSetup>,
  indices: BTreeMap<ShotFeature, Vec<usize>>,
}

/// Translate between a filtered list and the original cut order without
/// copying any placements. Both indices are zero-based.
#[derive(Clone, Copy)]
pub struct ShotRows<'a> {
  count: usize,
  indices: Option<&'a [usize]>,
}
impl ShotRows<'_> {
  pub fn len(self) -> usize {
    self.indices.map_or(self.count, <[_]>::len)
  }
  pub fn is_empty(self) -> bool {
    self.len() == 0
  }
  pub fn index(self, row: usize) -> Option<usize> {
    match self.indices {
      Some(indices) => indices.get(row).copied(),
      None => (row < self.count).then_some(row),
    }
  }
  pub fn row(self, index: usize) -> Option<usize> {
    match self.indices {
      Some(indices) => indices.binary_search(&index).ok(),
      None => (index < self.count).then_some(index),
    }
  }
}

impl ShotOverview {
  pub fn rows(&self, feature: Option<ShotFeature>) -> ShotRows<'_> {
    ShotRows {
      count: self.setups.len(),
      indices: feature.map(|f| self.indices(f)),
    }
  }

  pub(super) fn compile(project: &Project, cuts: &[Cut]) -> Result<Self, Error> {
    let mut scenes = BTreeMap::new();
    let mut inputs = BTreeMap::new();
    let mut view = Self {
      setups: Vec::with_capacity(cuts.len()),
      ..Default::default()
    };
    for (index, cut) in cuts.iter().enumerate() {
      let shot = project.shot(&cut.shot)?;
      let scene = if let Some(&cached) = scenes.get(&shot.source) {
        cached
      } else {
        let input = &project.get(&shot.source)?.object;
        let layout = input
          .stage()
          .map(|s| SceneLayout::read(s, input.lighting().is_some()));
        scenes.insert(&shot.source, layout);
        layout
      };
      let setup = ShotSetup {
        scene,
        perspective: matches!(shot.camera.projection, Projection::Perspective { .. }),
        lens: shot.camera.lens.is_some(),
        // A large nested graph must remain editable even if it exceeds
        // the input walk budget. Never report a partial set as complete.
        inputs: *inputs.entry(&cut.shot).or_insert_with(|| {
          project
            .picture_inputs(&cut.shot)
            .ok()
            .map(|v| PictureCounts::from_inputs(&v))
        }),
      };
      for feature in ShotFeature::ALL {
        if feature.matches(&setup) {
          view.indices.entry(feature).or_default().push(index);
        }
      }
      view.setups.push(setup);
    }
    Ok(view)
  }

  /// Filtered rows map to original, zero-based positions. Every
  /// occurrence keeps its own position, including both sides of a join.
  pub fn indices(&self, feature: ShotFeature) -> &[usize] {
    self.indices.get(&feature).map_or(&[], Vec::as_slice)
  }

  pub fn setup(&self, index: usize) -> Option<&ShotSetup> {
    self.setups.get(index)
  }

  pub fn counts(&self) -> BTreeMap<ShotFeature, usize> {
    ShotFeature::ALL
      .into_iter()
      .map(|f| (f, self.indices(f).len()))
      .collect()
  }
}

impl Project {
  pub fn shot_overview(&self, sequence: &Id) -> Result<&ShotOverview, Error> {
    Ok(&self.schedule(sequence)?.overview)
  }
}
