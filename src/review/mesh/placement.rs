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
  pub(super) positions: positions::Positions,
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
  pub(in crate::review) fn animation_inspection_button(
    &self,
    control: &'static str,
    id: &str,
  ) -> Stateful<Div> {
    let picked = self.picked_input_point(id).is_some();
    icon_button(
      control,
      Icon::Mesh,
      picked,
      if picked {
        "Inspect the part picked in Program    ⌥Y"
      } else {
        "Inspect this animation at the input frame · ⌥-click in Program to pick a part"
      },
    )
  }

  pub(in crate::review) fn inspect_animation(
    &mut self,
    id: &str,
    w: &mut Window,
    cx: &mut Context<Self>,
  ) -> Result<(), String> {
    let uv = self
      .picked_input_point(id)
      .map(|point| self.program_input_uv(id, point))
      .transpose()?;
    self.inspect_animation_at(id, uv, w, cx)
  }

  pub(super) fn inspect_animation_at(
    &mut self,
    id: &str,
    uv: Option<[f32; 2]>,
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
      .and_then(|path| Book::select(path, &a.id).ok())
      .is_some_and(|b| shot.link_reference(&b));
    let positions = positions::Positions::new(
      p.start_ms..p.end_ms.min(self.tape.duration()),
      &p.time,
      a.frames,
      a.fps,
      at,
    );
    draw.frame = positions.entry;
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
      positions,
      asset: a.clone(),
    });
    panel.stored[0] = draw.clone();
    panel.draw = draw;
    if let Some(uv) = uv {
      panel.parts = pick::Picking::from_program(&panel.draw, uv);
    }
    self.tape.layers.error = None;
    self.show_mesh(panel, w, cx)
  }

  fn latest_placement(&self, origin: &Origin) -> Option<&crate::scene::Placement> {
    if self.tape.sequence_id != origin.sequence {
      return None;
    }
    let stage = self.tape.recipe.scene.as_ref()?;
    let p = stage
      .tracks
      .iter()
      .find(|t| t.id == origin.track)?
      .at(origin.at)?;
    (p.id == origin.id).then_some(p)
  }

  pub(in crate::review) fn update_motion_positions(&mut self) {
    let Some(origin) = self.mesh.as_ref().and_then(|p| p.origin.as_ref()) else {
      return;
    };
    let positions = self.latest_placement(origin).and_then(|p| {
      let Source::Animation { animation: a } = &p.source else {
        return None;
      };
      if a.manifest != origin.asset.manifest
        || a.frames != origin.asset.frames
        || a.fps != origin.asset.fps
      {
        return None;
      }
      let span = p.start_ms..p.end_ms.min(self.tape.duration());
      span
        .contains(&origin.at)
        .then(|| positions::Positions::new(span, &p.time, a.frames, a.fps, origin.at))
    });
    if let Some(origin) = self.mesh.as_mut().and_then(|p| p.origin.as_mut()) {
      if let Some(positions) = positions {
        origin.positions = positions
      } else {
        origin.positions.nearest.fill(None)
      }
    }
  }

  pub(super) fn motion_position(&self, id: &str, applying: bool) -> Result<u64, String> {
    let panel = self
      .mesh
      .as_ref()
      .ok_or("Inspect a placed animation first.")?;
    let origin = panel
      .origin
      .as_ref()
      .filter(|o| o.id == id)
      .ok_or("Choose the inspected placement.")?;
    if !self.current_motion(origin) {
      return Err("Review the changed placement before navigating.".into());
    }
    if panel.playing() || panel.waiting() || panel.error.is_some() {
      return Err("Pause on a rendered animation frame first.".into());
    }
    if !applying && panel.controls_changed() {
      return Err("Apply or reset the preview before leaving it.".into());
    }
    origin.positions.nearest[panel.current_frame()]
      .ok_or_else(|| "This animation frame is skipped by the cut.".into())
  }

  pub(super) fn latest_motion(&self, origin: &Origin) -> Option<&Animation> {
    match &self.latest_placement(origin)?.source {
      Source::Animation { animation } => Some(animation),
      _ => None,
    }
  }

  pub(super) fn current_motion(&self, origin: &Origin) -> bool {
    self.latest_motion(origin) == Some(&origin.asset)
  }

  pub(super) fn apply_animation(&mut self, id: &str, cx: &mut Context<Self>) -> Result<(), String> {
    let panel = self.mesh.as_ref().ok_or("Open a placed animation first.")?;
    let origin = panel
      .origin
      .as_ref()
      .filter(|o| o.id == id)
      .ok_or("Choose the inspected placement.")?;
    if !self.current_motion(origin) {
      return Err("The animation changed. Review the timeline changes before applying.".into());
    }
    if !panel.controls_changed() {
      return Err("No animation controls have changed.".into());
    }
    let updated = panel.updated_motion(origin);
    self.replace_motion(id, updated, cx)
  }
}
