mod browser;
mod color;
mod discussion;
mod framing;
mod history;
mod inputs;
mod parts;
mod path;
mod rig;
mod shots;
mod spatial;
mod switches;
mod usage;

use super::*;
use crate::preview::{ModelTile, Tile, TileLayer};
use path::PartPath;
use std::{cell::RefCell, collections::BTreeMap, rc::Rc};

enum Reveal {
  /// Position within the scroll viewport before a change of view.
  KeepSelection(Pixels),
  Section(SharedString),
  Regroup,
}

impl Reveal {
  fn section(&self) -> &str {
    match self {
      Self::KeepSelection(_) => "expanded-layer",
      Self::Section(name) => name.as_ref(),
      Self::Regroup => SceneSection::Layers.key(),
    }
  }
}

#[derive(Clone, Copy)]
enum SceneSection {
  Layers,
  Motion,
  Lighting,
}

impl SceneSection {
  fn key(self) -> &'static str {
    match self {
      Self::Layers => "scene-layers",
      Self::Motion => "scene-motion",
      Self::Lighting => "scene-lighting",
    }
  }
}

/// Show the selected layer in long inspectors once, then leave scrolling
/// under the reviewer's control as time or an agent edit changes the pose.
#[derive(Default, Clone)]
pub struct InspectorScroll {
  handle: gpui::ScrollHandle,
  defer_reveal: bool,
  order: Rc<RefCell<LayerOrder>>,
  selected_top: Rc<std::cell::Cell<Option<Pixels>>>,
  requested: Rc<RefCell<Option<Reveal>>>,
  pub(super) camera_details: Rc<std::cell::Cell<Option<bool>>>,
  /// Disclosure belongs to this inspector, even across a seek or reorder.
  use_list: Rc<RefCell<inputs::UseList>>,
}

/// Only the order is held. Poses, thumbnails and time labels still follow
/// the picture, including when the selected actor has left the frame.
#[derive(Default)]
struct LayerOrder {
  anchor: Option<(Id, Time)>,
  pointing: bool,
}

impl InspectorScroll {
  fn order_time(&self, scene: &Id, at: Time, expanded: bool) -> Time {
    let mut order = self.order.borrow_mut();
    if (expanded || order.pointing || self.handle.offset().y < px(-0.5))
      && let Some((owner, time)) = &order.anchor
      && owner == scene
    {
      return *time;
    }
    order.anchor = Some((scene.clone(), at));
    at
  }

  pub fn following_selection(&self) -> bool {
    self.selected_top.get().is_some()
  }

  /// Preserve a visible header once. An explicit navigation request
  /// takes priority, and scrolling the selection away releases it.
  pub fn keep_layer_position(&self) {
    if let Some(top) = self.selected_top.get() {
      self
        .requested
        .borrow_mut()
        .get_or_insert(Reveal::KeepSelection(top));
    }
  }

  pub fn reveal(&self) {
    self.reveal_section("expanded-layer".into());
  }

  pub fn reveal_layers(&self) {
    self.requested.replace(Some(Reveal::Regroup));
  }

  pub(crate) fn reveal_section(&self, name: SharedString) {
    self.requested.replace(Some(Reveal::Section(name)));
  }

  pub(super) fn expanded(&self, row: Div, details: Div) -> Div {
    self.section(
      "expanded-layer".into(),
      column().flex_none().child(row).child(details),
    )
  }

  pub(super) fn section(&self, name: SharedString, content: Div) -> Div {
    let defer_reveal = self.defer_reveal;
    let handle = self.handle.clone();
    let requested = self.requested.clone();
    let selected_top = self.selected_top.clone();
    content.on_children_prepainted(move |rows, window, cx| {
      if name.as_ref() == "expanded-layer" {
        selected_top.set(
          rows
            .first()
            .filter(|r| window.content_mask().bounds.contains(&r.center()))
            .map(|r| r.top() - handle.bounds().top()),
        );
      }
      if defer_reveal
        || requested
          .borrow()
          .as_ref()
          .is_none_or(|r| r.section() != name.as_ref())
      {
        return;
      }
      let intent = requested.take();
      if let (Some(first), Some(last)) = (rows.first(), rows.last()) {
        let visible = handle.bounds();
        // Regrouping at the lower edge can leave only the header in sight.
        // Avoid scrolling a visible first part away from its camera controls.
        if matches!(intent, Some(Reveal::Regroup))
          && rows.get(1).is_some_and(|r| visible.contains(&r.center()))
        {
          return;
        }
        let offset = handle.offset();
        let top = first.top() - px(6.);
        let bottom = last.bottom() + px(6.);
        let dy = if let Some(Reveal::KeepSelection(y)) = intent {
          let limit = (visible.size.height - first.size.height - px(6.)).max(px(6.));
          visible.top() + y.clamp(px(6.), limit) - first.top()
        } else if top < visible.top() || bottom - top > visible.size.height {
          visible.top() - top
        } else if bottom > visible.bottom() {
          visible.bottom() - bottom
        } else {
          return;
        };
        if dy != px(0.) {
          handle.set_offset(point(offset.x, offset.y + dy));
          // An idle hidden viewer receives no platform frames. Send
          // one notification after layout so the new offset is painted.
          let view = window.current_view();
          cx.defer(move |cx| cx.notify(view));
        }
      }
    })
  }
}

/// Inspector offsets belong to a placement or a library selection. Bound
/// the number of inactive scroll handles even in a very long cut.
#[derive(Default)]
pub struct InspectorScrolls(RefCell<std::collections::VecDeque<(SharedString, InspectorScroll)>>);

impl Review {
  fn scene_jump(&self, from: SceneSection, to: SceneSection, cx: &mut Context<Self>) -> Div {
    let key = format!("jump-{}-{}", from.key(), to.key());
    let (image, tooltip) = match to {
      SceneSection::Layers => (Icon::Layers, "Show scene layers"),
      SceneSection::Motion => (Icon::Animation, "Show scene motion"),
      SceneSection::Lighting => (Icon::Light, "Show scene lighting"),
    };
    let jump = icon(SharedString::from(key.clone()), image, tooltip, false)
      .size(px(23.))
      .on_click(cx.listener(move |view, _, _, cx| {
        view.detail_scroll().reveal_section(to.key().into());
        cx.notify();
      }));
    self.trace_control(key, div().flex_none().child(jump))
  }

  pub(super) fn trace_control(&self, key: impl Into<String>, el: Div) -> Div {
    #[cfg(feature = "visual-tests")]
    return self.inspector_thumbnails.tracked_label(key.into(), el);
    #[cfg(not(feature = "visual-tests"))]
    {
      let _ = key;
      el
    }
  }

  fn detail_key(&self) -> SharedString {
    self.inspector_key(self.preview.inspected_cut(&self.model))
  }

  fn inspector_key(&self, cut: Option<&review_core::Cut>) -> SharedString {
    let m = &self.model;
    if self.coloring()
      && let Some(id) = &m.sequence
    {
      format!("grades/{id}").into()
    } else if let Some(source) = &m.source {
      format!("input/{source}").into()
    } else if let (Some(sequence), Some(cut)) = (&m.sequence, cut) {
      let side = if m.reference_only() {
        "reference"
      } else {
        "shot"
      };
      format!("{side}/{sequence}/{}", cut.placement).into()
    } else {
      "no-active-shot".into()
    }
  }

  pub fn detail_scroll(&self) -> InspectorScroll {
    let mut scroll = self.scroll_for(self.detail_key());
    // A new key in the same placement can add a transition above the
    // target. A new parent can move the entire row. Only consume the
    // request after laying out its picture, even when the ID is unchanged.
    scroll.defer_reveal = self.active_panel() == crate::review::Panel::Picture
      && (self.preview.held_token().is_some()
        || !self.transport.playing() && !self.preview.time_ready(&self.model));
    scroll
  }

  /// An explicit reveal can target the next placement before its first
  /// picture arrives. Do not consume it in the previous inspector.
  pub(crate) fn requested_detail_scroll(&self) -> InspectorScroll {
    self.scroll_for(self.inspector_key(self.model.timeline_cut()))
  }

  fn scroll_for(&self, id: SharedString) -> InspectorScroll {
    let mut items = self.inspector_scrolls.0.borrow_mut();
    let scroll = if let Some(i) = items.iter().position(|(key, _)| key == &id) {
      items.remove(i).unwrap().1
    } else {
      InspectorScroll::default()
    };
    items.push_front((id, scroll.clone()));
    items.truncate(65);
    scroll
  }
}

/// Observe visible samples after layout. The inspector and timeline have
/// independent scroll ranges, clipping masks and sets of requested frames.
#[derive(Default)]
pub struct VisibleThumbnails {
  visible: Rc<RefCell<BTreeMap<Tile, bool>>>,
  scheduled: BTreeMap<Tile, bool>,
  #[cfg(feature = "visual-tests")]
  links: Rc<RefCell<BTreeMap<String, [f32; 2]>>>,
}

impl VisibleThumbnails {
  pub(super) fn begin_frame(&self) {
    self.visible.borrow_mut().clear();
    #[cfg(feature = "visual-tests")]
    self.links.borrow_mut().clear();
  }

  pub(super) fn observe(&self, tile: Tile, thumbnail: Div) -> Div {
    self.observe_sample(tile, thumbnail, false)
  }

  fn observe_sample(&self, tile: Tile, thumbnail: Div, artwork: bool) -> Div {
    let visible = self.visible.clone();
    thumbnail.on_children_prepainted(move |children, window, _| {
      let clip = window.content_mask().bounds;
      if children.iter().any(|bounds| clip.intersects(bounds)) {
        visible
          .borrow_mut()
          .entry(tile.clone())
          .and_modify(|inspect| *inspect |= artwork)
          .or_insert(artwork);
      }
    })
  }

  #[cfg(feature = "visual-tests")]
  pub fn status(&self, preview: &crate::preview::Preview) -> serde_json::Value {
    let visible = self.visible.borrow();
    let ready = visible
      .keys()
      .filter(|tile| matches!(preview.tile(tile), Some(Ok(_))))
      .count();
    let samples = visible
      .keys()
      .map(|tile| {
        let mut info = serde_json::json!({
          "id":tile.id, "layer":tile.layer().map(|layer|&layer.id),
          "branch":tile.layer().is_some_and(|layer|layer.branch),
          "time":tile.time, "reference":tile.reference
        });
        if let crate::preview::TileView::Person { number, .. } = tile.view {
          info["person"] = number.into();
        }
        info
      })
      .collect::<Vec<_>>();
    let artwork = visible
      .iter()
      .filter(|(_, want)| **want)
      .map(|(tile, _)| {
        let bounds = preview.tile(tile).and_then(|p| p.as_ref().ok())?.artwork?;
        let rect = match bounds {
          review_render::AlphaBounds::Empty => serde_json::json!([]),
          review_render::AlphaBounds::Rect {
            left,
            top,
            right,
            bottom,
          } => serde_json::json!([left, top, right, bottom]),
        };
        Some(serde_json::json!({"id":tile.id,"at":tile.time,"rect":rect}))
      })
      .collect::<Vec<_>>();
    serde_json::json!({"artwork":artwork,"visible":visible.len(),"ready":ready,"links":*self.links.borrow(),"samples":samples})
  }

  #[cfg(feature = "visual-tests")]
  pub fn center(&self, key: &str) -> Option<[f32; 2]> {
    self.links.borrow().get(key).copied()
  }

  #[cfg(feature = "visual-tests")]
  fn tracked_label(&self, key: String, label: Div) -> Div {
    let links = self.links.clone();
    label.on_children_prepainted(move |children, w, _| {
      if let Some(bounds) = children.first() {
        let center = bounds.center();
        if w.content_mask().bounds.contains(&center) {
          links
            .borrow_mut()
            .insert(key.clone(), [center.x.into(), center.y.into()]);
        }
      }
    })
  }

  pub fn changed(&self) -> bool {
    self.scheduled != *self.visible.borrow()
  }

  pub fn schedule(&mut self, samples: &mut Vec<Tile>) {
    self.scheduled.clone_from(&self.visible.borrow());
    samples.extend(self.scheduled.keys().cloned());
  }

  pub fn needs_artwork(&self, tile: &Tile) -> bool {
    self.scheduled.get(tile) == Some(&true)
  }
}

fn heading(icon: Icon, label: &'static str) -> Div {
  row()
    .h(px(31.))
    .flex_none()
    .gap(px(7.))
    .child(icon.draw(SOFT, 15.))
    .child(strong(label, TEXT, 12.))
}

fn field(key: impl Into<SharedString>, value: impl Into<SharedString>) -> Div {
  row()
    .flex_none()
    .py(px(3.))
    .gap_1()
    .child(txt(key, SOFT, 12.).flex_none())
    .child(space())
    .child(mono(value, TEXT, 11.))
}

pub(super) fn detail(label: impl Into<SharedString>) -> Div {
  div()
    .flex_none()
    .text_size(px(12.))
    .text_color(rgb(SOFT))
    .line_height(px(18.))
    .child(label.into())
}

pub(super) fn section() -> Div {
  column()
    .flex_none()
    .px(px(14.))
    .py(px(9.))
    .gap(px(2.))
    .border_b_1()
    .border_color(rgb(EDGE))
}

pub(super) fn kind(obj: &Object) -> (Icon, &'static str) {
  match obj {
    Object::Media(m) => match m.media {
      MediaKind::Lut3d { .. } => (Icon::Color, "3D color table"),
      MediaKind::Frames(_) => (Icon::Frames, "PNG frames"),
      MediaKind::Image { .. } => (Icon::Image, "Image"),
      MediaKind::Video { .. } => (Icon::Video, "Video"),
      MediaKind::Panorama { .. } => (Icon::Video, "360° video"),
      MediaKind::Audio { .. } => (Icon::Music, "Audio"),
    },
    Object::Scene2D(_) => (Icon::Layers, "Scene 2D"),
    Object::Scene3D(_) => (Icon::Scene, "Scene 3D"),
    Object::Geometry(_) => (Icon::Scene, "Geometry"),
    Object::Animation(_) => (Icon::Animation, "Animation"),
    Object::Title(_) => (Icon::Title, "Title"),
    Object::Clip(_) => (Icon::Shot, "Clip"),
    Object::Shot(_) => (Icon::Camera, "Shot"),
    Object::Sequence(_) => (Icon::Video, "Sequence"),
  }
}

impl Review {
  fn inspector_thumbnail(&self, id: &Id, width: f32, height: f32) -> Div {
    self.inspector_thumbnails.observe(
      Tile::live(id.clone(), None),
      self.thumbnail(id, width, height),
    )
  }

  fn sample_thumbnail(&self, id: &Id, at: Time, width: f32, height: f32) -> Div {
    self.side_thumbnail(id, at, width, height, false)
  }

  fn side_thumbnail(&self, id: &Id, at: Time, width: f32, height: f32, reference: bool) -> Div {
    // During playback use the nearest already scheduled timeline sample.
    // A pause requests the exact time without disturbing frame lookahead.
    let tile = Tile {
      reference,
      ..Tile::live(id.clone(), Some(at))
    };
    self.detail_tile(tile, width, height)
  }

  fn moving_thumbnails(&self) -> bool {
    self.transport.playing() || matches!(self.drag, Some(Drag::Scrub { .. }))
  }

  fn detail_tile(&self, mut tile: Tile, width: f32, height: f32) -> Div {
    tile.follow_pose(
      &self.model,
      self.preview.shown_project(&self.model),
      self.preview.monitor_slot(&self.model),
    );
    // History links to a fixed sequence instant need their exact sample
    // even while the playhead moves. A transition follows it on either side.
    let moving = self.moving_thumbnails()
      && if tile.reference {
        self
          .model
          .reference
          .as_ref()
          .is_some_and(|r| r.project.shot(&tile.id).is_ok())
      } else {
        self.model.project.sequence(&tile.id).is_err()
      };
    let still = if moving {
      if let Some((key, image)) = self.preview.nearest(&tile) {
        // Keep this instance in the working set until the exact sample
        // is requested on pause. Never borrow a neighbouring instance.
        tile = key.clone();
        Some(image)
      } else {
        match tile.layer() {
          Some(layer) if layer.tracks_pose() => {
            if let Some(queued) = self.preview.queued_sample(&tile) {
              tile = queued.clone();
            }
          }
          Some(TileLayer { id, .. }) => {
            if let Some(item) = self
              .model
              .project
              .get(&tile.id)
              .ok()
              .and_then(|e| e.object.layer(id))
            {
              tile.time = Some(item.span.start);
            }
          }
          None => {}
        }
        self.preview.tile(&tile)
      }
    } else {
      self.preview.tile(&tile)
    };
    let base = row()
      .flex_none()
      .justify_center()
      .w(px(width))
      .h(px(height))
      .bg(rgb(DARK))
      .rounded(px(3.))
      .overflow_hidden();
    let content = match still {
      Some(Ok(sample)) => base.child(monitor::still(sample.image.clone())),
      Some(Err(_)) => base.child(Icon::Hidden.draw(AMBER, 13.)),
      None
        if moving && !tile.reference && matches!(tile.view, crate::preview::TileView::Picture) =>
      {
        self.thumbnail(&tile.id, width, height)
      }
      None => base.child(space()),
    };
    if moving && matches!(tile.view, crate::preview::TileView::Picture) {
      content
    } else {
      self.inspector_thumbnails.observe(tile, content)
    }
  }
  pub(super) fn thumbnail(&self, id: &Id, width: f32, height: f32) -> Div {
    self.source_tile(&Tile::live(id.clone(), None), width, height)
  }

  pub(super) fn source_tile(&self, tile: &Tile, width: f32, height: f32) -> Div {
    let id = &tile.id;
    let base = row()
      .flex_none()
      .justify_center()
      .bg(rgb(DARK))
      .w(px(width))
      .h(px(height))
      .rounded(px(4.))
      .overflow_hidden();
    if let Some(frame) = self.preview.tile(tile) {
      return match frame {
        Ok(sample) => base.child(monitor::still(sample.image.clone())),
        Err(_) => base.child(Icon::Hidden.draw(AMBER, 16.)),
      };
    }
    if matches!(tile.view, crate::preview::TileView::Person { .. }) {
      return base.child(Icon::Clock.draw(DIM, 14.));
    }
    let Ok(entry) = self.model.project.get(id) else {
      return base;
    };
    match &entry.object {
      Object::Animation(a) => base
        .bg(rgb(0x182b2f))
        .p(px(4.))
        .child(plots::motion_thumbnail(a)),
      _ if crate::model::is_audio(&self.model.project, id) => {
        let used = self
          .model
          .sequence
          .as_ref()
          .and_then(|seq| self.model.project.sequence(seq).ok())
          .is_some_and(|s| s.audio.len() == 1 && s.audio[0].source == *id);
        let wave = if self.model.source.as_ref() == Some(id) {
          Some(&self.source_wave)
        } else {
          used.then_some(&self.waveform)
        };
        if let Some(w) = wave.filter(|w| !w.data.is_empty()) {
          base
            .bg(rgb(0x212f45))
            .px(px(4.))
            .child(plots::waveform(w.data.clone(), BLUE))
        } else {
          base.bg(rgb(0x212f45)).child(Icon::Music.draw(BLUE, 17.))
        }
      }
      _ => base.child(kind(&entry.object).0.draw(DIM, 14.)),
    }
  }

  /// Link a filmed clip to its shot or scene using the displayed pose.
  /// Unrelated links and explicit shared motion keep the input clock.
  fn inspector_input(&self, id: &Id, at: Time) -> Action {
    let m = &self.model;
    let p = &m.project;
    let follow = || {
      let displayed = self.preview.monitor_slot(m);
      let nested = m.driving_layer()?.enter(p, id, displayed)?;
      if nested.input_time(p)? != at {
        return None;
      }
      let inside = nested.opened?;
      let used = p.get(&nested.owner).ok()?.object.layer(&nested.layer)?;
      Some(Action::InspectPerformance {
        owner: nested.owner,
        layer: nested.layer,
        source: nested.source,
        inside: Some(inside),
        at: used.span.start.sample_plus(nested.local).ok()?,
      })
    };
    if !m.reference_only()
      && let Some(action) = follow()
    {
      return action;
    }
    Action::InspectInput { id: id.clone(), at }
  }

  fn link(&self, id: &Id, at: Time, key: &'static str, cx: &mut Context<Self>) -> Stateful<Div> {
    let project = self.preview.shown_project(&self.model);
    let mut name = crate::model::label_in(project, id);
    if project.frame_sequence(id).is_some()
      && let Ok(member) = project.render_member(id, at)
    {
      name = format!("#{} · {name}", member.number);
    }
    let action = self.inspector_input(id, at);
    let image = project
      .get(id)
      .map(|e| kind(&e.object).0)
      .unwrap_or(Icon::Image);
    let caption = txt(name.clone(), TEXT, 12.);
    #[cfg(feature = "visual-tests")]
    let caption = self.inspector_thumbnails.tracked_label(key.into(), caption);
    clickable(key, format!("Inspect {name}"))
      .w_full()
      .h(px(31.))
      .gap(px(7.))
      .px_2()
      .rounded(px(5.))
      .bg(rgb(RAISED))
      .hover(|s| s.bg(rgb(HOVER)))
      .child(image.draw(MINT, 15.))
      .child(caption)
      .child(space())
      .child(Icon::Arrow.draw(DIM, 13.))
      .on_click(cx.listener(move |v, _, w, c| v.apply_displayed(action.clone(), w, c)))
  }

  pub(super) fn inspector(&self, width: f32, window: &Window, cx: &mut Context<Self>) -> Div {
    let mut head = row()
      .flex_none()
      .h(px(45.))
      .px(px(if width < 250. { 6. } else { 12. }))
      .gap(px(if width < 250. { 3. } else { 8. }))
      .border_b_1()
      .border_color(rgb(EDGE));
    use crate::review::Panel;
    for (name, history) in [("Inspector", false), ("History", true)] {
      let selected = self.active_panel()
        == if history {
          Panel::History
        } else {
          Panel::Picture
        };
      head = head.child(
        clickable(name, name)
          .h_full()
          .px_1()
          .border_b_2()
          .border_color(rgb(if selected { MINT } else { PANEL }))
          .hover(|s| s.bg(rgb(RAISED)))
          .child(strong(name, if selected { TEXT } else { SOFT }, 13.))
          .on_click(
            cx.listener(move |v, _, w, c| v.apply(Action::HistoryPanel { open: history }, w, c)),
          ),
      );
    }
    let mix = self.model.source.is_none() && self.model.sequence.is_some();
    let color = self.model.can_inspect_color();
    if color || mix {
      head = head.child(space());
      if color {
        let label = if self.coloring() {
          "Return to shot details"
        } else {
          "Inspect color in Camera"
        };
        head = head.child(self.trace_control(
          "color-panel",
          div().flex_none().child(button(
            cx,
            "color-panel",
            Icon::Color,
            label,
            self.coloring(),
            Action::ColorPanel {
              open: !self.coloring(),
              focus: None,
            },
          )),
        ));
      }
    }
    if mix {
      head = head.child(button(
        cx,
        "mix-panel",
        Icon::Mixer,
        "Inspect the sequence mix",
        self.mixing(),
        Action::MixerPanel {
          open: !self.mixing(),
          placement: None,
        },
      ));
    }
    let mut frame = column()
      .w(px(width))
      .flex_none()
      .bg(rgb(PANEL))
      .border_l_1()
      .border_color(rgb(DARK))
      .when(!self.reading_comments(), |el| el.child(head));
    if self.reading_comments() {
      return frame.child(self.comments_panel(cx));
    }
    if self.history_open() && self.model.reference.is_some() {
      return frame.child(self.changes_panel(cx));
    }
    if self.history_open() && self.versions.exports_open {
      return frame.child(self.exports_panel(cx));
    }
    if self.active_panel() == Panel::Picture {
      let scroll = self.detail_scroll();
      scroll.selected_top.set(None);
      scroll.order.borrow_mut().pointing =
        window.is_window_hovered() && scroll.handle.bounds().contains(&window.mouse_position());
    }
    let (key, body) = if self.coloring() {
      let (tools, body) = self.color_details(cx);
      frame = frame.child(tools);
      (self.detail_key(), body)
    } else if self.mixing() {
      (SharedString::from("mix-panel-scroll"), self.mix_details(cx))
    } else if self.history_open() {
      (self.history_key(), self.versions(cx))
    } else if let Some(id) = &self.model.source {
      (self.detail_key(), self.source_details(id, cx))
    } else {
      (self.detail_key(), self.shot_details(cx))
    };
    frame.child(
      column()
        .flex_1()
        .id(key)
        .overflow_y_scroll()
        .when(self.active_panel() == Panel::Picture, |el| {
          // A paused picture can acquire a new order as the pointer leaves.
          el.on_mouse_exit(cx.listener(|_, _, _, cx| cx.notify()))
        })
        .when(
          matches!(self.active_panel(), Panel::Picture | Panel::Color),
          |el| el.track_scroll(&self.detail_scroll().handle),
        )
        .child(body),
    )
  }
}
