//! A separate viewing surface. No timeline placement, draft or source file is
//! modified when switching shots, changing motion gains or isolating layers.
use super::*;
use crate::mesh::{Backdrop, Book, Draw, Mode, Picture, Shot, Worker};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
  sync::{Arc, mpsc::TryRecvError},
  time::Instant,
};

mod exposure;
mod pick;
mod placement;
mod pose;
mod positions;
mod reconcile;
mod view;

type Image = Arc<gpui::RenderImage>;

// Land on opposite sides so the two commands can alternate across a
// crossing. With a single event, pressing Next again compares its two frames.
fn order_target(changes: &[usize], at: usize, previous: bool) -> Option<usize> {
  let &first = changes.first()?;
  let next = changes.partition_point(|&frame| frame <= at);
  if previous || (changes.len() == 1 && at == first) {
    let n = if next == 0 { changes.len() } else { next };
    Some(changes[n - 1] - 1)
  } else {
    Some(changes.get(next).copied().unwrap_or(first))
  }
}

#[cfg(test)]
#[test]
fn change_navigation_compares_both_sides_and_wraps() {
  assert_eq!(order_target(&[], 0, false), None);
  assert_eq!(order_target(&[1], 0, false), Some(1));
  assert_eq!(order_target(&[1], 1, false), Some(0));
  assert_eq!(order_target(&[2, 7], 0, true), Some(6));
  assert_eq!(order_target(&[2, 7], 7, true), Some(6));
  assert_eq!(order_target(&[2, 7], 6, false), Some(7));
  assert_eq!(order_target(&[2, 7], 7, false), Some(2));
}

struct Pair {
  request: Draw,
  highlight: Option<crate::mesh::Highlight>,
  timeline: Option<Draw>,
  left: Option<Image>,
  right: Image,
  artwork_size: [u32; 2],
  bounds: Option<[f32; 4]>,
  reference_error: Option<String>,
}

fn image(frame: crate::render::Frame) -> Image {
  let pixels = image::RgbaImage::from_raw(frame.width, frame.height, frame.bgra)
    .expect("worker validated byte count");
  Arc::new(gpui::RenderImage::new([image::Frame::new(pixels)]))
}

#[derive(Deserialize)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
enum Action {
  State,
  Pick {
    point: [f32; 2],
  },
  FindPart,
  ClearExposure,
  PickMode {
    enabled: bool,
  },
  SelectPart {
    id: Option<String>,
  },
  Open,
  Inspect {
    placement_id: String,
    program_point: Option<[f32; 2]>,
  },
  Locate {
    placement_id: String,
  },
  Apply {
    placement_id: String,
    #[serde(default)]
    locate: bool,
  },
  Rebase {
    placement_id: String,
    if_sync: String,
    #[serde(default)]
    choices: reconcile::Choices,
  },
  Close,
  Shot {
    id: String,
  },
  Seek {
    frame: usize,
  },
  OrderChange {
    #[serde(default)]
    previous: bool,
  },
  Mode {
    mode: Mode,
  },
  Backdrop {
    value: Backdrop,
  },
  FrameArtwork,
  FramePart,
  HighlightPart {
    enabled: bool,
  },
  FollowPart {
    enabled: bool,
  },
  Fit,
  Wire {
    enabled: bool,
  },
  Loop {
    enabled: bool,
  },
  Play,
  Pause,
  Parameter {
    id: String,
    strength: f32,
  },
  Layer {
    id: String,
    visible: bool,
  },
  Solo {
    id: Option<String>,
  },
  Reset,
}

/// Source-local navigation. None of these fields belong in a draw request,
/// a motion pin, or the comparison against an uncommitted edit.
#[derive(Default)]
struct Inspector {
  selected: usize,
  linked_only: bool,
  parameters: gpui::ScrollHandle,
  curves: gpui::ScrollHandle,
  layers: gpui::ScrollHandle,
}

impl Inspector {
  fn select(&mut self, index: usize) {
    if index != self.selected && self.linked_only {
      self.layers.scroll_to_item(0);
    }
    self.selected = index;
    self.parameters.scroll_to_item(index);
    self.curves.scroll_to_item(index);
  }
}

pub(super) struct Panel {
  origin: Option<placement::Origin>,
  picker: Option<view::Picker>,
  decisions: reconcile::Decisions,
  pub(super) viewport: viewer::Settings,
  notice: Option<String>,
  book: Arc<Book>,
  worker: Worker,
  draw: Draw,
  stored: Vec<Draw>,
  inspector: Inspector,
  other_inspectors: std::collections::HashMap<usize, Inspector>,
  timeline: Option<Draw>,
  pending: Option<crate::mesh::Request>,
  exposure: Option<exposure::Exposure>,
  parts: pick::Picking,
  retry_reference: bool,
  shown: Option<Pair>,
  start: Option<(Instant, usize)>,
  looping: bool,
  error: Option<String>,
}

impl Panel {
  fn open(path: &std::path::Path) -> anyhow::Result<Self> {
    Self::from_book(Book::load(path)?)
  }

  fn from_book(book: Book) -> anyhow::Result<Self> {
    let book = Arc::new(book);
    let worker = Worker::start(book.clone())?;
    let stored: Vec<_> = book
      .shots
      .iter()
      .enumerate()
      .map(|(i, s)| {
        let mut d = s.draw(i);
        d.frame = s.frames * 2 / 3;
        d
      })
      .collect();
    Ok(Self {
      origin: None,
      picker: None,
      decisions: Default::default(),
      viewport: Default::default(),
      notice: None,
      draw: stored[0].clone(),
      stored,
      inspector: Default::default(),
      other_inspectors: Default::default(),
      worker,
      book,
      timeline: None,
      pending: None,
      exposure: None,
      parts: Default::default(),
      retry_reference: false,
      shown: None,
      start: None,
      looping: true,
      error: None,
    })
  }

  fn shot(&self) -> &Shot {
    &self.book.shots[self.draw.shot]
  }

  pub(super) fn playing(&self) -> bool {
    self.start.is_some()
  }

  pub(super) fn waiting(&self) -> bool {
    // A retry can have the very same shot, controls and frame as the
    // displayed fallback. Wait for its new answer before reporting ready.
    self.error.is_none()
      && (self.pending.is_some() || self.exposure_request().is_some() || self.needs_picture())
  }

  fn needs_picture(&self) -> bool {
    self.parts.point().is_some()
      || self.retry_reference
      || self.shown.as_ref().is_none_or(|p| {
        p.request != self.draw
          || p.timeline != self.timeline
          || p.highlight.map(|h| h.slot) != self.highlight_slot()
      })
  }

  fn current_pair(&self) -> Option<&Pair> {
    self.shown.as_ref().filter(|p| {
      p.request.shot == self.draw.shot
        && p.request.mode == self.draw.mode
        && p.request.backdrop == self.draw.backdrop
        && p.timeline == self.timeline
        && self.error.is_none()
    })
  }

  fn reference_error(&self) -> Option<&str> {
    self.current_pair()?.reference_error.as_deref()
  }

  fn displayed_pair(&self) -> Option<&Pair> {
    let pair = self.current_pair()?;
    let d = &pair.request;
    // Playback can present a frame behind the clock. Only frame the
    // displayed pixels, and never use bounds from an earlier selection.
    if d.frame != self.current_frame()
      || d.solo != self.draw.solo
      || d.visible != self.draw.visible
      || d.strengths != self.draw.strengths
      || d.wire != self.draw.wire
    {
      return None;
    }
    Some(pair)
  }

  fn artwork_bounds(&self) -> Option<[f32; 4]> {
    self.displayed_pair()?.bounds
  }

  fn remove_pair(&mut self, cx: &mut App) {
    if let Some(pair) = self.shown.take() {
      if let Some(left) = pair.left {
        cx.drop_image(left, None);
      }
      cx.drop_image(pair.right, None);
    }
  }

  fn present(&mut self, d: Draw, pic: Picture, cx: &mut App) {
    self.remove_pair(cx);
    self.track_presented_part(&d);
    self.shown = Some(Pair {
      request: d,
      highlight: pic.highlight,
      timeline: self.timeline.clone(),
      left: pic.left.map(image),
      artwork_size: [pic.right.width, pic.right.height],
      bounds: pic.bounds,
      right: image(pic.right),
      reference_error: pic.reference_error,
    });
  }

  fn poll(&mut self, cx: &mut Context<Review>) -> bool {
    if let Some((at, first)) = self.start {
      let count = self.shot().frames;
      let n = first + (at.elapsed().as_secs_f64() * self.shot().rate as f64) as usize;
      if n >= count && !self.looping {
        self.draw.frame = count - 1;
        self.start = None;
        cx.notify();
      } else {
        self.draw.frame = n % count
      }
    }
    self.parts.retain_pose(&self.draw, self.start.is_some());
    self.retain_exposure();
    if let Some(mut request) = self.pending.take() {
      match self.worker.answers.try_recv() {
        Ok(result) => {
          // Do not let a late seek or a previous shot replace a newer request.
          if let Some(query) = request.scan {
            self.accept_exposure(query, &request.draw, result);
          } else if let Some(point) = request.point {
            if request.draw == self.draw {
              self.accept_part(point, result);
            }
          } else {
            let frame = request.draw.frame;
            if self.start.is_some() {
              request.draw.frame = self.draw.frame
            }
            if request.draw == self.draw
              && request.timeline == self.timeline
              && request.highlight == self.highlight_slot()
            {
              request.draw.frame = frame;
              match result {
                Ok(crate::mesh::Answer::Frame(picture)) => self.present(request.draw, picture, cx),
                Ok(crate::mesh::Answer::Hits(_) | crate::mesh::Answer::Coverage(_)) => {
                  unreachable!("expected a rendered frame")
                }
                Err(error) => {
                  self.error = Some(error);
                  self.start = None;
                }
              }
            }
          }
          cx.notify();
        }
        Err(TryRecvError::Empty) => self.pending = Some(request),
        Err(TryRecvError::Disconnected) => self.error = Some("Motion worker stopped.".into()),
      }
    }
    if self.pending.is_none() && self.waiting() {
      let request = crate::mesh::Request {
        scan: if self.needs_picture() {
          None
        } else {
          self.exposure_request()
        },
        point: self.parts.point(),
        highlight: self.highlight_slot(),
        draw: self.draw.clone(),
        timeline: self.timeline.clone(),
        retry_reference: std::mem::take(&mut self.retry_reference),
      };
      if self.worker.requests.try_send(request.clone()).is_ok() {
        self.pending = Some(request);
      } else {
        self.error = Some("Motion worker unavailable.".into());
      }
    }
    if self.error.is_some() {
      self.start = None
    }
    self.start.is_some() || self.pending.is_some()
  }

  fn frame_bounds(&mut self, bounds @ [l, t, r, b]: [f32; 4], fraction: f32) {
    self.place_bounds(bounds, fraction / (r - l).max(b - t));
  }

  fn place_bounds(&mut self, [l, t, r, b]: [f32; 4], zoom: f32) {
    let zoom = zoom.clamp(1., viewer::MAX_ZOOM);
    self.viewport.zoom = zoom;
    self.viewport.center = if zoom > 1. {
      [(l + r) * 0.5, (t + b) * 0.5]
    } else {
      [0.5; 2]
    };
  }

  fn action(&mut self, action: Action) -> Result<(), String> {
    match action {
      Action::State
      | Action::Open
      | Action::Inspect { .. }
      | Action::Apply { .. }
      | Action::Locate { .. }
      | Action::Rebase { .. }
      | Action::Close => return Ok(()),
      Action::Pick { point } => return self.request_part(point),
      Action::FindPart => return self.find_part(),
      Action::ClearExposure => self.exposure = None,
      Action::SelectPart { id } => {
        let slot = id
          .map(|id| {
            self
              .shot()
              .layers
              .iter()
              .position(|p| p.id == id)
              .ok_or("Unknown layer.")
          })
          .transpose()?;
        self.focus_part(slot);
        return Ok(());
      }
      Action::PickMode { enabled } => {
        self.focus_part(None);
        self.parts.enabled = enabled;
        return Ok(());
      }
      Action::Shot { id } if self.origin.is_some() => {
        if self.shot().id != id {
          return Err("Close the placed animation to browse other sources.".into());
        }
      }
      Action::Shot { id } => {
        let index = self
          .book
          .shots
          .iter()
          .position(|s| s.id == id)
          .ok_or("Unknown motion shot.")?;
        self.stored[self.draw.shot] = self.draw.clone();
        let mut next = self.stored[index].clone();
        next.mode = self.draw.mode;
        next.wire = self.draw.wire && self.book.shots[next.shot].has_grid();
        next.backdrop = self.draw.backdrop;
        if self.draw.shot != index {
          self.parts = Default::default();
          self.viewport = Default::default();
          self
            .other_inspectors
            .insert(self.draw.shot, std::mem::take(&mut self.inspector));
          self.inspector = self.other_inspectors.remove(&index).unwrap_or_default();
        }
        self.draw = next;
        self.start = None;
      }
      Action::OrderChange { previous } => {
        self.draw.frame = order_target(self.shot().order_changes(), self.current_frame(), previous)
          .ok_or("No change in layer order in this shot.")?;
        self.start = None;
      }
      Action::Seek { frame } => {
        if frame >= self.shot().frames {
          return Err("Frame outside this shot.".into());
        }
        if self.exposure_request().is_some() {
          self.exposure = None;
        }
        self.start = None;
        self.draw.frame = frame;
      }
      Action::Play => {
        if self.draw.frame + 1 == self.shot().frames {
          self.draw.frame = 0
        }
        self.start = Some((Instant::now(), self.draw.frame))
      }
      Action::Pause => {
        if self.start.take().is_some()
          && let Some(p) = &self.shown
          && p.request.shot == self.draw.shot
        {
          self.draw.frame = p.request.frame;
        }
      }
      Action::Mode { mode: Mode::Source } if !self.has_reference() => {
        return Err("No matching source movie. Compare the rigid and animated artwork.".into());
      }
      Action::Mode { mode } => {
        self.retry_reference =
          mode == Mode::Source && (self.draw.mode != mode || self.reference_error().is_some());
        self.draw.mode = mode;
      }
      Action::Backdrop { value } => self.draw.backdrop = value,
      Action::HighlightPart { enabled } => {
        if enabled && self.parts.slot().is_none() {
          return Err("Select a part to highlight.".into());
        }
        if enabled && !self.can_highlight() {
          return Err("Leave alpha or wire view to highlight a part.".into());
        }
        self.parts.highlight = enabled;
      }
      Action::FollowPart { enabled } => self.set_follow(enabled)?,
      Action::Fit => {
        self.release_follow();
        self.parts.cancel_framing();
        self.viewport = Default::default();
      }
      Action::FrameArtwork => {
        let bounds = self
          .artwork_bounds()
          .ok_or("No visible artwork on this frame.")?;
        self.release_follow();
        self.frame_bounds(bounds, 0.86);
      }
      Action::FramePart => {
        let bounds = self
          .selected_part_bounds()
          .ok_or("Pause on a visible part to frame it.")?;
        self.release_follow();
        self.frame_bounds(bounds, 0.78);
      }
      Action::Wire { enabled } => {
        if enabled && !self.shot().has_grid() {
          return Err("This animation has no mesh edges.".into());
        }
        self.draw.wire = enabled;
      }
      Action::Loop { enabled } => self.looping = enabled,
      Action::Parameter { id, strength } => {
        let i = self
          .shot()
          .parameters
          .iter()
          .position(|p| p.id == id)
          .ok_or("Unknown parameter.")?;
        if !(0.0..=2.0).contains(&strength) {
          return Err("Strength must be between zero and two.".into());
        }
        self.draw.strengths[i] = strength;
        self.focus_parameter(i);
      }
      Action::Layer { id, visible } => {
        let i = self
          .shot()
          .layers
          .iter()
          .position(|p| p.id == id)
          .ok_or("Unknown layer.")?;
        self.draw.visible[i] = visible;
        self.draw.solo = None;
      }
      Action::Solo { id } => {
        self.draw.solo = id
          .map(|v| {
            self
              .shot()
              .layers
              .iter()
              .position(|l| l.id == v)
              .ok_or("Unknown layer.")
          })
          .transpose()?;
        if self.draw.solo.is_some() && self.parts.slot() != self.draw.solo {
          self.focus_part(None);
        }
      }
      Action::Reset if self.origin.is_some() => {
        self.parts.highlight = false;
        let original = &self.stored[0];
        self.draw.strengths.clone_from(&original.strengths);
        self.draw.visible.clone_from(&original.visible);
        self.draw.solo = original.solo;
        self.draw.wire = false;
      }
      Action::Reset => {
        self.parts.highlight = false;
        self.draw.visible.fill(true);
        self.draw.solo = None;
        self.draw.strengths.fill(1.);
        self.draw.wire = false;
      }
    }
    self.error = None;
    Ok(())
  }

  fn current_frame(&self) -> usize {
    self
      .shown
      .as_ref()
      .filter(|p| p.request.shot == self.draw.shot && self.start.is_some())
      .map_or(self.draw.frame, |p| p.request.frame)
  }

  fn toggle(&self) -> Action {
    if self.start.is_some() {
      Action::Pause
    } else {
      Action::Play
    }
  }
  fn step(&self, delta: isize) -> Action {
    Action::Seek {
      frame: self
        .current_frame()
        .saturating_add_signed(delta)
        .min(self.shot().frames - 1),
    }
  }

  fn surface_state(&self, slot: usize) -> Option<Value> {
    let shot = self.shot();
    let part = &shot.layers[slot];
    let base = &shot.layers[part.support()?];
    Some(
      json!({"layer":base.id,"label":base.label,"cells":part.surface_cells(),"grid":base.grid()}),
    )
  }

  fn attachment_ids(&self, slot: usize) -> Vec<&str> {
    let shot = self.shot();
    shot
      .attachments(slot)
      .map(|i| shot.layers[i].id.as_str())
      .collect()
  }

  fn selected_part_state(&self, frame: usize) -> Option<Value> {
    let shot = self.shot();
    let slot = self.parts.slot()?;
    let part = shot.layers.get(slot)?;
    let parameters = shot
      .parameters
      .iter()
      .enumerate()
      .filter(|(i, _)| part.driven_by(*i))
      .map(|(_, p)| &p.id)
      .collect::<Vec<_>>();
    Some(json!({
      "id":part.id, "label":part.label,"pose":part.pose(frame),
      "surface":self.surface_state(slot),"attachments":self.attachment_ids(slot),
      "draw_rank":shot.draw_rank(frame,slot),
      "rgb_gain":part.rgb_gain(shot, frame, &self.draw.strengths),
      "grid":part.grid(),"bounds":self.selected_part_bounds(),
      "parameter_ids":parameters
    }))
  }

  fn state(&self, details: bool) -> Value {
    let d = &self.draw;
    let s = self.shot();
    let frame = self.current_frame();
    let hidden: Vec<_> = s
      .layers
      .iter()
      .zip(&d.visible)
      .filter(|(_, visible)| !**visible)
      .map(|(l, _)| &l.id)
      .collect();
    let strengths: std::collections::BTreeMap<_, _> = s
      .parameters
      .iter()
      .zip(&d.strengths)
      .map(|(p, strength)| (&p.id, *strength))
      .collect();
    let mut state = json!({
      "attached": true, "open": true, "shot": s.id, "frame": frame, "frames": s.frames,
      "focus_sigma":s.focus_sigma(frame, &d.strengths),"focus_parameter":s.focus_parameter(),
      "shot_index":d.shot,"shot_count":self.book.shots.len(),
      "source_frame": frame+s.start_frame, "rate": s.rate, "mode": d.mode,
      "playing": self.playing(), "loop": self.looping, "wire": d.wire,
      "backdrop":d.backdrop, "artwork_bounds":self.artwork_bounds(),
      "artwork_size":self.current_pair().map(|p|p.artwork_size),
      "pending": self.waiting(), "error": self.error, "reference_error": self.reference_error(),
      "solo": d.solo.map(|i| &s.layers[i].id),
      "highlight_part": self.parts.highlight, "part_highlight": self.highlight_state(),
      "following_part":self.parts.follow.is_some(), "follow_visible":self.parts.follow.map(|f| f.visible),
      "picking": self.parts.enabled, "pick": self.parts.state(s,details),
      "selected_part":self.selected_part_state(frame),
      "part_exposure":self.exposure_state(details),
      "selected_parameter":self.part_parameter(self.inspector.selected).then(|| &s.parameters[self.inspector.selected].id),
      "pose_curves":self.parts.pose_curves,
      "linked_layers_only":self.inspector.linked_only,
      "hidden": hidden, "strengths": strengths,
      "zoom":self.viewport.zoom,"center":self.viewport.center
    });
    if let Some(origin) = &self.origin {
      state["placement"] = json!({"id":origin.id,"sequence_id":origin.sequence,"track":origin.track,"time_ms":origin.at,"changed":self.controls_changed(),"has_reference":origin.reference,"entry_frame":origin.positions.entry,
      "frame_ms":origin.positions.nearest[frame]});
    }
    if details {
      state["draw_order"] = json!(
        s.draw_order(frame)
          .iter()
          .map(|&i| &s.layers[i].id)
          .collect::<Vec<_>>()
      );
      state["order_changes"] = json!(s.order_changes());
      state["shots"] = json!(
        self
          .book
          .shots
          .iter()
          .map(|s| json!({"id":s.id,"label":s.label,"frames":s.frames}))
          .collect::<Vec<_>>()
      );
      state["layers"] = json!(
        s.layers
          .iter()
          .enumerate().map(|(i,l)| json!({"id":l.id,"label":l.label,"grid":l.grid(),
             "surface":self.surface_state(i),"attachments":self.attachment_ids(i),"z_index":l.pose(frame).z_index,
             "rgb_gain":l.rgb_gain(s, frame, &d.strengths),
             "light_parameters":s.parameters.iter().enumerate().filter(|(i,_)|l.lit_by(*i)).map(|(_,param)|&param.id).collect::<Vec<_>>(),
             "parameter_ids":s.parameters.iter().enumerate()
               .filter(|(i,_)| l.driven_by(*i))
               .map(|(_,param)|&param.id).collect::<Vec<_>>()}))
          .collect::<Vec<_>>()
      );
      state["parameters"] = Value::Array(
        s.parameters
          .iter()
          .zip(&d.strengths)
          .map(|(p, gain)| {
            json!({
              "id": p.id, "label": p.label, "strength": gain, "value": p.samples[frame] * gain
            })
          })
          .collect(),
      );
    }
    state
  }
}

impl Review {
  pub(crate) fn start_with_mesh(&mut self, path: PathBuf, w: &mut Window, cx: &mut Context<Self>) {
    self.mesh_path = Some(path);
    self.apply_mesh(Action::Open, w, cx);
  }

  pub(super) fn pin_motion(
    &self,
    id: &str,
    use_preview: bool,
  ) -> Result<crate::scene::Animation, String> {
    if use_preview {
      let p = self
        .mesh
        .as_ref()
        .filter(|p| p.shot().id == id)
        .ok_or("Preview the requested animation first.")?;
      if let Some(origin) = &p.origin {
        return Ok(p.updated_motion(origin));
      }
      return p
        .shot()
        .freeze(&self.clips_dir, Some(&p.draw))
        .map_err(|e| e.to_string());
    }
    Book::select(
      self
        .mesh_path
        .as_deref()
        .ok_or("No motion study attached.")?,
      id,
    )
    .and_then(|shot| shot.freeze(&self.clips_dir, None))
    .map_err(|e| format!("{e:#}"))
  }

  pub(super) fn mesh_state(&self, details: bool) -> Value {
    self.mesh.as_ref().map_or_else(
      || json!({"open":false,"attached":self.mesh_path.is_some()}),
      |p| {
        let mut state = p.state(details);
        if let Some(origin) = &p.origin {
          state["placement"]["sync"] = self.animation_sync(p, origin).state();
        }
        state
      },
    )
  }

  pub(super) fn poll_mesh(&mut self, cx: &mut Context<Self>) -> bool {
    self.mesh.as_mut().is_some_and(|m| m.poll(cx))
  }

  pub(super) fn toggle_motion_picture(&mut self, w: &mut Window, cx: &mut Context<Self>) {
    if let Some(p) = &self.mesh {
      self.apply_mesh(p.toggle(), w, cx)
    }
  }

  fn open_mesh(&mut self, w: &mut Window, cx: &mut Context<Self>) -> Result<(), String> {
    if self.mesh.is_some() {
      return Ok(());
    }
    self.can_open_mesh(w)?;
    let path = self
      .mesh_path
      .as_deref()
      .ok_or("No motion study attached.")?;
    let panel = Panel::open(path).map_err(|e| format!("{e:#}"))?;
    self.show_mesh(panel, w, cx)
  }

  fn can_open_mesh(&self, w: &Window) -> Result<(), String> {
    if self.notes.composing()
      || self.scrub.is_some()
      || self.viewer.dragging()
      || self.tape.dragging()
      || self.jog.is_some()
      || self.preview_drag.is_some()
      || self.source_viewer_dragging()
      || self.panel_drag.is_some()
      || self.comparison.active()
      || self.assets.open()
      || self.clock.editing(w)
    {
      return Err("Finish the current review action before opening motion.".into());
    }
    Ok(())
  }

  fn show_mesh(
    &mut self,
    panel: Panel,
    w: &mut Window,
    cx: &mut Context<Self>,
  ) -> Result<(), String> {
    self.clear_skim(cx);
    self.close_source_menu(cx);
    self.project_tabs.close();
    self.pause_for_input(cx);
    self.assets.stop();
    self.mesh = Some(panel);
    self.poll_source_viewer(cx);
    self.poll_mesh(cx);
    self.focus_player(w, cx);
    cx.notify();
    Ok(())
  }

  fn command_mesh(
    &mut self,
    action: Action,
    w: &mut Window,
    cx: &mut Context<Self>,
  ) -> Result<(), String> {
    if let Action::Inspect {
      placement_id,
      program_point,
    } = action
    {
      let uv = program_point
        .map(|point| self.program_input_uv(&placement_id, point))
        .transpose()?;
      return self.inspect_animation_at(&placement_id, uv, w, cx);
    }
    if let Action::Rebase {
      placement_id,
      if_sync,
      choices,
    } = action
    {
      self.rebase_animation(&placement_id, &if_sync, &choices)?;
      self.poll_mesh(cx);
      cx.notify();
      return Ok(());
    }
    if let Action::Apply {
      placement_id,
      locate,
    } = action
    {
      let at = locate
        .then(|| self.motion_position(&placement_id, true))
        .transpose()?;
      self.apply_animation(&placement_id, cx)?;
      self.command_mesh(Action::Close, w, cx)?;
      if let Some(at) = at {
        self.seek_tape(at, 0., cx)
      }
      return Ok(());
    }
    if let Action::Locate { placement_id } = action {
      let at = self.motion_position(&placement_id, false)?;
      self.command_mesh(Action::Close, w, cx)?;
      self.seek_tape(at, 0., cx);
      return Ok(());
    }
    if matches!(action, Action::Open) {
      return self.open_mesh(w, cx);
    }
    if matches!(action, Action::State) {
      return Ok(());
    }
    if matches!(
      action,
      Action::Mode {
        mode: Mode::Timeline
      }
    ) && self.timeline_draw().is_none()
    {
      return Err("Choose a placed animation with matching artwork on the timeline.".into());
    }
    let panel = self.mesh.as_mut().ok_or("Open motion review first.")?;
    if matches!(action, Action::Close) {
      self.cancel_view_pan(cx);
      if let Some(mut m) = self.mesh.take() {
        m.remove_pair(cx)
      }
      self.slider_drag = None;
      self.focus_player(w, cx);
    } else {
      let selecting = matches!(action, Action::Shot { .. });
      panel.action(action)?;
      if selecting && panel.picker.take().is_some() {
        self.focus_player(w, cx);
      }
      self.follow_timeline_motion();
      self.poll_mesh(cx);
    }
    cx.notify();
    Ok(())
  }

  pub(super) fn agent_mesh(
    &mut self,
    mut command: Value,
    w: &mut Window,
    cx: &mut Context<Self>,
  ) -> Result<Value, String> {
    command
      .as_object_mut()
      .ok_or("Expected a motion command.")?
      .remove("op");
    let action = serde_json::from_value::<Action>(command).map_err(|e| e.to_string())?;
    self.command_mesh(action, w, cx)?;
    Ok(self.mesh_state(true))
  }

  fn apply_mesh(&mut self, a: Action, w: &mut Window, cx: &mut Context<Self>) {
    if let Err(e) = self.command_mesh(a, w, cx) {
      if let Some(p) = &mut self.mesh {
        p.notice = Some(e)
      } else {
        self.status = Some(e)
      }
      cx.notify();
    }
  }

  #[cfg(feature = "visual-tests")]
  pub(super) fn selected_motion_parameter(&self) -> Option<usize> {
    self.mesh.as_ref().map(|p| p.inspector.selected)
  }

  pub(super) fn mesh_slider(
    &mut self,
    index: Option<usize>,
    value: Option<f32>,
    cx: &mut Context<Self>,
  ) {
    let Some(p) = self.mesh.as_mut() else { return };
    let a = if let Some(i) = index {
      let Some(param) = p.shot().parameters.get(i) else {
        return;
      };
      Action::Parameter {
        id: param.id.clone(),
        strength: value.unwrap_or(0.5).clamp(0., 1.) * 2.,
      }
    } else {
      Action::Seek {
        frame: (value.unwrap_or(0.).clamp(0., 1.) * (p.shot().frames - 1) as f32).round() as usize,
      }
    };
    if p.action(a).is_ok() {
      p.poll(cx);
      cx.notify()
    }
  }
}
