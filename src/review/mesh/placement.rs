//! Inspect the rig stored on one placement. Scrubbing, testing a gain and
//! returning to the cut never mutate the animation or move the parent.
use super::*;
use crate::scene::{Animation, Source};

pub(super) struct Origin {
  pub(super) sequence: Option<String>,
  pub(super) track: String,
  pub(super) id: String,
  pub(super) at: u64,
  pub(super) reference: bool,
  pub(super) asset: Animation,
}

impl Panel {
  pub(super) fn has_reference(&self) -> bool {
    self.origin.as_ref().is_none_or(|o| o.reference)
  }

  pub(super) fn controls_changed(&self) -> bool {
    let original = &self.stored[0];
    self.draw.strengths != original.strengths
      || self.draw.visible != original.visible
      || self.draw.solo != original.solo
  }

  pub(super) fn updated_motion(&self, origin: &Origin) -> Animation {
    let mut updated = origin.asset.clone();
    if self.controls_changed() {
      self.shot().copy_controls(&self.draw, &mut updated);
    }
    updated
  }
}

impl Review {
  pub(in crate::review) fn inspect_animation(
    &mut self,
    id: &str,
    w: &mut Window,
    cx: &mut Context<Self>,
  ) -> Result<(), String> {
    if self.mesh.is_some() || self.preview.is_none() || self.comparing_versions() {
      return Err("Choose an animation on the active timeline.".into());
    }
    self.can_open_mesh(w)?;
    let at = self.scene_time();
    let (track, p) = self
      .tape
      .recipe
      .scene
      .as_ref()
      .and_then(|s| {
        s.tracks
          .iter()
          .find_map(|t| t.at(at).filter(|p| p.id == id).map(|p| (&t.id, p)))
      })
      .ok_or("Move the playhead inside this placement.")?;
    let Source::Animation { animation: a } = &p.source else {
      return Err("Choose an animation placement.".into());
    };
    let dir = crate::scene::assets::directory(&self.clips_dir).map_err(|e| e.to_string())?;
    let (mut shot, mut draw) =
      crate::mesh::Animator::validate(&dir, a).map_err(|e| e.to_string())?;
    let reference = self
      .mesh_path
      .as_ref()
      .and_then(|path| Book::load(path).ok())
      .is_some_and(|b| shot.link_reference(&b));
    let ms = p
      .time
      .source_ms(at - p.start_ms, p.source.duration(&Default::default())?);
    draw.frame =
      (crate::render::clock::frame_at_rate(ms as u64, a.fps as u64) as usize).min(a.frames - 1);
    if !reference {
      draw.mode = Mode::Rigid;
    }
    let mut panel = Panel::from_book(Book { shots: vec![shot] }).map_err(|e| e.to_string())?;
    panel.origin = Some(Origin {
      sequence: self.tape.sequence_id.clone(),
      id: id.into(),
      track: track.clone(),
      at,
      reference,
      asset: a.clone(),
    });
    panel.stored[0] = draw.clone();
    panel.draw = draw;
    self.tape.layers.error = None;
    self.show_mesh(panel, w, cx)
  }

  pub(super) fn current_motion(&self, origin: &Origin) -> bool {
    self.tape.sequence_id == origin.sequence
      && self.tape.recipe.scene.as_ref().is_some_and(|s| {
        s.tracks.iter().any(|t| {
          t.id == origin.track
            && t.at(origin.at).is_some_and(|p| {
              p.id == origin.id
                && matches!(&p.source,Source::Animation{animation} if *animation==origin.asset)
            })
        })
      })
  }

  pub(super) fn apply_animation(&mut self, id: &str, cx: &mut Context<Self>) -> Result<(), String> {
    let panel = self.mesh.as_ref().ok_or("Open a placed animation first.")?;
    let origin = panel
      .origin
      .as_ref()
      .filter(|o| o.id == id)
      .ok_or("Choose the inspected placement.")?;
    if !self.current_motion(origin) {
      return Err("The animation changed. Reopen the placement to inspect the latest edit.".into());
    }
    if !panel.controls_changed() {
      return Err("No animation controls have changed.".into());
    }
    let updated = panel.updated_motion(origin);
    self.replace_motion(id, updated, cx)
  }
}
