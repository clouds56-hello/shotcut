//! Scene rows are pinned to an authored scene, independent of the
//! current playhead. The model owns the clocks. This file only assigns
//! simultaneous occurrences to separate drawing rows.
use crate::model::Model;
use anyhow::{Result, ensure};
use review_core::{Id, SceneTracks};
use std::{cmp::Reverse, collections::BinaryHeap};

pub struct SceneLanes {
  pub tracks: SceneTracks,
  pub rows: Vec<SceneLane>,
}

pub struct SceneLane {
  pub layer: usize,
  pub repeated: bool,
  pub intervals: Vec<super::LayerStrip>,
}

impl Model {
  pub fn pin_scene(&mut self, id: Option<Id>, branch: Option<Id>) -> Result<()> {
    let Some(id) = id else {
      ensure!(branch.is_none(), "a branch requires a scene");
      self.scene_lanes = None;
      self.lane_notice = None;
      return Ok(());
    };
    let sequence = self
      .sequence
      .as_ref()
      .ok_or_else(|| anyhow::anyhow!("select a sequence"))?;
    ensure!(
      !self.reference_only(),
      "Open a working sequence to inspect scene layers"
    );
    self.scene_lanes = Some(SceneLanes::projected(
      &self.project,
      sequence,
      &id,
      branch.as_ref(),
    )?);
    self.lane_notice = None;
    Ok(())
  }

  /// Keep the scene if a new graph no longer contains the pinned group.
  /// An explicit request with an invalid ID must instead fail atomically.
  pub(crate) fn restore_lanes(&mut self, scene: Id, branch: Option<Id>) {
    self.scene_lanes = None;
    self.lane_notice = None;
    let Some(sequence) = &self.sequence else {
      return;
    };
    let Ok(parts) = self.project.scene_parts(&scene) else {
      return;
    };
    let branch = branch.filter(|root| parts.get(root).is_some_and(|part| part.descendants > 0));
    let tracks = self.project.tracks_for(sequence, &scene, branch.as_ref());
    match tracks.and_then(|tracks| {
      if tracks.layers.is_empty() || tracks.routes.is_empty() {
        return Ok(None);
      }
      SceneLanes::arrange(tracks).map(Some)
    }) {
      Ok(lanes) => self.scene_lanes = lanes,
      Err(error) => {
        // Do not reject an incoming edit because a derived view became
        // too large. Keep the film available and explain the lost rows.
        self.lane_notice = Some(format!(
          "Closed {} tracks · {error} · Try a smaller group",
          self.label(&scene)
        ));
      }
    }
  }

  pub(crate) fn update_scene_lanes(&mut self) {
    if let Some(previous) = self.scene_lanes.take()
      && Some(&previous.tracks.sequence) == self.sequence.as_ref()
      && !self.reference_only()
    {
      // An edit can remove the last route or turn a scene into a
      // different kind of object. Never keep stale geometry.
      self.restore_lanes(previous.tracks.scene, previous.tracks.branch);
    }
  }
}

impl SceneLanes {
  pub fn selection_outside(&self, m: &Model) -> bool {
    self.tracks.branch.as_ref().is_some_and(|root| {
      m.selected_part().is_some_and(|(owner, id)| {
        owner == &self.tracks.scene
          && m.project.scene_parts(owner).is_ok_and(|parts| {
            parts
              .get(root)
              .zip(parts.get(id))
              .is_some_and(|(branch, part)| !branch.branch_range().contains(&part.order))
          })
      })
    })
  }

  /// Match the selected occurrence, including the two simultaneous
  /// placements of a shared scene during a transition.
  pub(crate) fn selected_row(&self, m: &Model) -> Option<usize> {
    let (owner, id) = m.selected_part()?;
    if owner != &self.tracks.scene || m.source.is_some() {
      return None;
    }
    let mut fallback = None;
    for (i, row) in self.rows.iter().enumerate() {
      let layer = &self.tracks.layers[row.layer];
      if &layer.layer != id {
        continue;
      }
      if !row.repeated {
        return Some(i);
      }
      fallback.get_or_insert(i);
      if let Some(placement) = m.inspected_cut().map(|cut| &cut.placement)
        && row
          .intervals
          .iter()
          .filter_map(|strip| strip.interval)
          .any(|(_, k)| &self.tracks.routes[layer.intervals[k].route].placement == placement)
      {
        return Some(i);
      }
    }
    fallback
  }

  pub fn projected(
    project: &review_core::Project,
    sequence: &Id,
    scene: &Id,
    branch: Option<&Id>,
  ) -> Result<Self> {
    let tracks = project.tracks_for(sequence, scene, branch)?;
    ensure!(
      !tracks.routes.is_empty(),
      "This scene does not appear in the selected sequence"
    );
    ensure!(!tracks.layers.is_empty(), "This scene has no layers");
    Ok(Self::arrange(tracks)?)
  }

  fn arrange(tracks: SceneTracks) -> Result<Self, review_core::Error> {
    let mut rows = vec![];
    for (layer, item) in tracks.layers.iter().enumerate().rev() {
      let first_row = rows.len();
      let mut ends = BinaryHeap::new();
      for (index, interval) in item.intervals.iter().enumerate() {
        let span = interval.span;
        let end = span.end()?;
        let i = match ends.peek() {
          Some(Reverse((until, _))) if *until <= span.start => ends.pop().unwrap().0.1,
          _ => {
            rows.push(SceneLane {
              repeated: false,
              layer,
              intervals: vec![],
            });
            rows.len() - 1
          }
        };
        ends.push(Reverse((end, i)));
        rows[i].intervals.push(super::LayerStrip {
          owner: tracks.scene.clone(),
          layer: item.layer.clone(),
          start: span.start,
          end,
          interval: Some((layer, index)),
        });
      }
      if rows.len() > first_row + 1 {
        for row in &mut rows[first_row..] {
          row.repeated = true;
        }
      }
      // A disabled or entirely trimmed layer still has an identity in
      // the scene. Keep the empty row available for inspection.
      if item.intervals.is_empty() {
        rows.push(SceneLane {
          repeated: false,
          layer,
          intervals: vec![],
        });
      }
    }
    Ok(Self { tracks, rows })
  }
}
