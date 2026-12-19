//! Local review state travels with a parked tab. No inspector interaction
//! belongs to the edit recipe or the history of the sequence.
use super::view::{info, layer_color, line, source_label};
use super::*;
use std::cell::{Cell, RefCell};

const LAYER_ROW: f32 = 26.;

fn compact_layer_rows(room: Pixels) -> usize {
  // Retain the two headers, source controls and several property rows.
  let available = f32::from(room);
  let budget = (available - 205.).min(available * 0.48);
  ((budget / LAYER_ROW) as usize).clamp(1, 10)
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(default)]
pub(in crate::review) struct LayerBookmark {
  open: bool,
  selected: Option<String>,
  show_all: bool,
  #[serde(default, skip_serializing_if = "std::ops::Not::not")]
  properties: bool,
  compared: Option<String>,
  #[serde(skip_serializing_if = "Vec::is_empty")]
  solo_tracks: Vec<String>,
  #[serde(skip_serializing_if = "std::ops::Not::not")]
  contribution: bool,
  #[serde(skip_serializing_if = "background::Background::is_grid")]
  background: background::Background,
  #[serde(skip_serializing_if = "std::ops::Not::not")]
  continuity: bool,
}

#[derive(Default)]
pub(in crate::review) struct Selection {
  pub(in crate::review) open: bool,
  pub(in crate::review) error: Option<String>,
  pub(super) show_all: bool,
  pub(in crate::review) properties: bool,
  pub(in crate::review) move_id: Option<String>,
  pub(super) properties_scroll: gpui::ScrollHandle,
  pub(super) properties_focus: RefCell<Option<(String, bool)>>,
  pub(in crate::review) picker: super::pick::Picker,
  pub(in crate::review) note_zoom: Option<viewer::Settings>,
  pub(in crate::review) inspected_note: Option<notes::NoteInspection>,
  pub(in crate::review) pool_query: Option<String>,
  pub(in crate::review) compared: Option<String>,
  pub(in crate::review) filter: LayerFilter,
  pub(in crate::review) confirm_visibility: bool,
  pub(super) contribution: bool,
  pub(super) background: background::Background,
  pub(super) continuity: bool,
  pub(super) pin_preview: Option<Box<super::compare::PinPreview>>,
  selected: Option<String>,
  list: gpui::ScrollHandle,
  reveal: Cell<Option<(usize, usize)>>,
  panel_rows: std::rc::Rc<Cell<Option<(bool, usize)>>>,
  pub(in crate::review) preview_changes: Vec<String>,
  pub(super) duration: RefCell<HashMap<String, u64>>,
  posters: RefCell<HashMap<String, std::sync::Arc<str>>>,
  pub(super) lanes: gpui::ScrollHandle,
  pub(super) band: RefCell<Option<(usize, usize, usize)>>,
}

impl tape::SourceTape {
  pub(in crate::review) fn working_layer_view(&self) -> Option<LayerBookmark> {
    let tape = self
      .preview_return
      .as_ref()
      .map_or(self, |saved| &saved.tape);
    (tape.recipe.scene.is_some() || tape.layers.open).then(|| tape.layers.bookmark())
  }
}

impl Selection {
  pub(in crate::review) fn reveal_track(&self) {
    self.band.take();
  }

  pub(super) fn focus(&mut self, id: String) {
    self.open = true;
    self.error = None;
    self.selected = Some(id);
    self.properties = false;
    self.move_id = None;
    self.note_zoom = None;
    self.inspected_note = None;
    self.picker.reset_hit();
    self.reveal.set(None);
    self.reveal_track();
  }

  fn bookmark(&self) -> LayerBookmark {
    LayerBookmark {
      open: self.open,
      selected: self.selected.clone(),
      show_all: self.show_all,
      properties: self.properties,
      compared: self.compared.clone(),
      solo_tracks: self.filter.solo_tracks.clone(),
      contribution: self.contribution,
      background: self.background,
      continuity: self.continuity,
    }
  }

  pub(in crate::review) fn restore(&mut self, saved: &LayerBookmark, stage: Option<&Stage>) {
    self.open = saved.open;
    self.show_all = saved.show_all;
    self.properties = saved.properties;
    self.background = saved.background;
    self.continuity = saved.continuity;
    self.contribution = saved.contribution;
    self.selected = saved.selected.clone();
    self.filter.solo_tracks.clone_from(&saved.solo_tracks);
    self.compared = if saved.open {
      saved.compared.clone()
    } else {
      None
    };
    self.refresh(stage);
  }

  pub(in crate::review) fn for_scene(open: bool) -> Self {
    Self {
      open,
      ..Default::default()
    }
  }

  pub(in crate::review) fn refresh(&mut self, stage: Option<&Stage>) {
    self.duration.get_mut().clear();
    self.posters.get_mut().clear();
    self.picker.reset_hit();
    self.pin_preview = None;
    if let Some(id) = &self.compared
      && id != "primary"
      && !stage.is_some_and(|s| s.tracks.iter().any(|t| t.id == *id))
    {
      self.compared = None;
    }
    self.contribution &= self.compared.is_some() && stage.is_some();
    self.confirm_visibility = false;
    self.filter.preview.refresh(stage);
    self.filter.solo_tracks.retain(|id| {
      self.compared.is_none()
        && stage.is_some_and(|s| id == "primary" || s.tracks.iter().any(|t| t.id == *id))
    });
    if let Some(id) = &self.selected
      && !matches!(id.as_str(), "primary" | "camera")
      && !stage.is_some_and(|s| s.entries().any(|p| p.id == *id))
    {
      self.selected = None;
    }
  }

  fn target<'a>(&'a self, stage: Option<&'a Stage>, at: u64) -> &'a str {
    let focus = self.selected.as_deref();
    if let Some(id @ ("primary" | "camera")) = focus {
      return id;
    }
    let Some(stage) = stage else { return "primary" };
    // A reviewer follows a track through a cut. A gap must never make a
    // control silently edit the last frame of an earlier placement.
    if let Some(id) = focus
      && let Some(track) = stage
        .tracks
        .iter()
        .find(|track| track.placements.iter().any(|p| p.id == id))
      && let Some(p) = track.at(at)
    {
      return &p.id;
    }
    stage
      .tracks
      .iter()
      .filter(|t| !t.hidden)
      .filter_map(|t| t.at(at))
      .filter(|p| {
        let pose = p.surface.pose_at(at - p.start_ms);
        !p.surface.hidden
          && pose.opacity > 0.
          && !pose
            .project(stage.camera_at(at), p.surface.world, 16. / 9.)
            .behind_camera()
      })
      .min_by_key(|p| match p.source {
        Source::Sequence { .. } => 0,
        Source::Animation { .. } | Source::Frames { .. } => 1,
        Source::Clip { .. } => 2,
        _ => 3,
      })
      .map_or("primary", |p| p.id.as_str())
  }
}

pub(super) fn name<'a>(t: &'a Track, p: &'a Placement) -> &'a str {
  if t.placements.len() == 1 && !t.name.is_empty() {
    &t.name
  } else if let Source::Animation { animation } = &p.source {
    &animation.label
  } else if let Source::Clip { clip_id } = &p.source {
    clip_id
  } else if let Source::Text { text, .. } = &p.source {
    text
  } else {
    &p.id
  }
}

pub(super) fn measured(view: &Review, id: &'static str, button: Stateful<Div>) -> Stateful<Div> {
  #[cfg(feature = "visual-tests")]
  {
    button.relative().child(view.measure_monitor(id))
  }
  #[cfg(not(feature = "visual-tests"))]
  {
    let _ = (view, id);
    button
  }
}

pub(super) struct Row<'a> {
  pub(super) number: usize,
  pub(super) layer: Option<(&'a Track, &'a Placement)>,
  active: bool,
  depth: f32,
  pub(super) hidden: bool,
  pub(super) behind: bool,
}

impl Row<'_> {
  pub(super) fn id(&self) -> &str {
    self.layer.map_or("primary", |(_, p)| p.id.as_str())
  }
}

pub(super) fn rows(stage: &Stage, at: u64, all: bool) -> Vec<Row<'_>> {
  monitored_rows(stage, at, all, &filter::UNFILTERED)
}

pub(super) fn monitored_rows<'a>(
  stage: &'a Stage,
  at: u64,
  all: bool,
  filter: &LayerFilter,
) -> Vec<Row<'a>> {
  let camera = stage.camera_at(at);
  let pose = stage.primary.pose_at(at);
  let mut rows = vec![Row {
    number: 1,
    layer: None,
    active: true,
    depth: stage.primary.sort_depth(&pose, camera, true),
    hidden: filter.track_hidden("primary", stage.primary.hidden) || pose.opacity == 0.,
    behind: pose
      .project(camera, stage.primary.world, 16. / 9.)
      .behind_camera(),
  }];
  for (i, t) in stage.tracks.iter().enumerate() {
    let mut add = |p| {
      let p: &Placement = p;
      let local = p.local(at);
      let pose = p.surface.pose_at(local.unwrap_or(0));
      rows.push(Row {
        number: i + 2,
        layer: Some((t, p)),
        active: local.is_some(),
        depth: p.surface.sort_depth(&pose, camera, false),
        hidden: filter.hidden(t, p) || pose.opacity == 0.,
        behind: local.is_some()
          && pose
            .project(camera, p.surface.world, 16. / 9.)
            .behind_camera(),
      })
    };
    if all {
      t.placements.iter().for_each(add)
    } else if let Some(p) = t.at(at) {
      add(p)
    }
  }
  // Inspect the frontmost picture first. The full index keeps the same
  // stable track numbers as the timeline, then increasing output time.
  if all {
    rows.sort_by_key(|r| std::cmp::Reverse(r.number))
  } else {
    rows.reverse();
    rows.sort_by(|a, b| a.depth.total_cmp(&b.depth))
  }
  rows
}

impl Review {
  // A track with just one placement can supply the author's title. For
  // repeated shots, prefer the actual input to a generated clip ID.
  pub(in crate::review) fn layer_title<'a>(&'a self, t: &'a Track, p: &'a Placement) -> &'a str {
    if let Some(label) = self.credited_label(p) {
      label
    } else if t.placements.len() == 1 && !t.name.is_empty() {
      &t.name
    } else if let Some(index) = self.layer_clip_row(&p.source) {
      self.library.clips[index].input_title()
    } else {
      name(t, p)
    }
  }

  pub(in crate::review) fn layer_tip(&self, p: &Placement) -> String {
    let source = self
      .layer_clip_row(&p.source)
      .map(|i| self.library.clips[i].input_tip())
      .unwrap_or_else(|| source_label(&p.source));
    format!("{source}\nPlacement  {}", p.id)
  }

  pub(in crate::review) fn layer_poster_key(&self, p: &Placement) -> std::sync::Arc<str> {
    let mut keys = self.tape.layers.posters.borrow_mut();
    keys
      .entry(p.id.clone())
      .or_insert_with(|| {
        control::fingerprint(&(
          &p.source,
          &p.time,
          p.start_ms,
          p.end_ms.min(self.tape.duration()),
        ))
        .into()
      })
      .clone()
  }

  pub(in crate::review) fn layer_input(&self, p: &Placement) -> Option<crate::render::LayerInput> {
    self.bound_input(&self.tape, p)
  }

  pub(super) fn bound_input(
    &self,
    tape: &tape::SourceTape,
    p: &Placement,
  ) -> Option<crate::render::LayerInput> {
    // A direct source has one binding. Building two maps of the entire
    // project for each visible poster makes dense tracks slow to open.
    let clips = match &p.source {
      Source::Clip { .. } => {
        std::slice::from_ref(&self.library.clips[self.layer_clip_row(&p.source)?])
      }
      Source::Sequence { .. } => &self.library.clips[..],
      _ => &[],
    };
    crate::render::LayerInput::new(
      p,
      tape.duration(),
      clips,
      self.source_dir.as_deref()?,
      &self.clips_dir,
      tape.sequence_id.as_deref(),
    )
    .ok()
  }

  pub(in crate::review) fn inspecting_layers(&self) -> bool {
    self.preview.is_some()
      && self.tape.layers.open
      && !self.comparison.active()
      && !self.comparing_versions()
  }

  pub(in crate::review) fn scene_target(&self) -> Option<&str> {
    if !self.inspecting_layers() {
      return None;
    }
    // Comparison owns the Inspector. A gap in its input has no editable
    // target even if there are other pictures in Program.
    if let Some(id) = self.layer_comparison() {
      if id == "primary" {
        return Some("primary");
      }
      let track = self
        .tape
        .recipe
        .scene
        .as_ref()?
        .tracks
        .iter()
        .find(|t| t.id == id)?;
      let p = track.at(self.scene_time())?;
      return self
        .tape
        .layers
        .pin_preview
        .as_ref()
        .is_none_or(|pin| pin.id == p.id)
        .then_some(&p.id);
    }
    Some(
      self
        .tape
        .layers
        .target(self.tape.recipe.scene.as_deref(), self.scene_time()),
    )
  }

  pub(in crate::review) fn scene_time(&self) -> u64 {
    self
      .tape_position()
      .min(self.tape.duration().saturating_sub(1))
  }

  pub(in crate::review) fn select_layer(
    &mut self,
    id: String,
    w: &mut Window,
    cx: &mut Context<Self>,
  ) {
    self.inspect_layer(id, cx);
    self.focus_player(w, cx);
  }

  // A deferred hit can finish after the user has moved keyboard focus.
  // Only direct input should transfer focus to the player.
  pub(in crate::review) fn inspect_layer(&mut self, id: String, cx: &mut Context<Self>) {
    self.close_outputs(cx);
    self.set_panels(None, Some(true));
    let track = (id == "primary").then(|| id.clone()).or_else(|| {
      self
        .tape
        .recipe
        .scene
        .as_ref()?
        .tracks
        .iter()
        .find(|t| t.placements.iter().any(|p| p.id == id))
        .map(|t| t.id.clone())
    });
    let comparing = self.layer_comparison().is_some();
    let a = &mut self.tape.layers;
    a.focus(id);
    if comparing
      && a
        .pin_preview
        .as_ref()
        .is_some_and(|p| Some(&p.id) != a.selected.as_ref())
    {
      self.compare_layer(None, cx);
    } else if comparing && a.pin_preview.is_none() && a.compared != track {
      self.compare_layer(track, cx);
    }
    cx.notify()
  }

  pub(in crate::review) fn exit_scene_panel(&mut self, cx: &mut Context<Self>) {
    self.tape.layers.open = false;
    self.tape.layers.inspected_note = None;
    self.tape.layers.move_id = None;
    self.tape.layers.picker = Default::default();
    if self.clear_layer_pair() && self.monitor_view() == crate::render::View::Program {
      self.set_monitor_view(crate::render::View::Program, cx);
    }
    cx.notify()
  }

  pub(in crate::review) fn inspect_shot_section(
    &mut self,
    section: studio::Section,
    cx: &mut Context<Self>,
  ) {
    self.close_outputs(cx);
    if self.tape.layers.open {
      self.exit_scene_panel(cx)
    }
    self.studio.section = section;
  }

  pub(in crate::review) fn scene_button(
    &self,
    inspector: bool,
    cx: &Context<Self>,
  ) -> Option<Stateful<Div>> {
    self.preview.as_ref()?;
    if self.comparison.active() || self.comparing_versions() {
      return None;
    }
    let open = self.inspecting_layers() && inspector;
    let button = icon_button(
      "scene-open",
      Icon::Layers,
      open,
      if open {
        "Return to V1 inspector"
      } else {
        "Show layers at the playhead"
      },
    );
    Some(
      measured(self, "scene-open", button).on_click(cx.listener(move |v, _, w, cx| {
        if v.show_selected_note_layer(w, cx) {
          return;
        }
        if open {
          v.exit_scene_panel(cx)
        } else if v.tape.layers.open {
          v.set_panels(None, Some(true));
          v.focus_player(w, cx);
          cx.notify()
        } else {
          let id = v
            .tape
            .layers
            .selected
            .clone()
            .unwrap_or_else(|| "primary".into());
          v.select_layer(id, w, cx)
        }
      })),
    )
  }

  pub(in crate::review) fn layer_inspector(&self, height: Pixels, cx: &Context<Self>) -> Div {
    let compact = self.timeline_collapsed();
    let budget = self.tape.layers.panel_rows.clone();
    let target = move |room| {
      if compact {
        return compact_layer_rows(room);
      }
      let limit = if height < px(610.) {
        2
      } else if height < px(790.) {
        3
      } else {
        5
      };
      // Reserve the stack title, source heading and one complete property.
      let usable = f32::from(room) - 34. - 2. * 28.;
      ((usable / LAYER_ROW) as usize).clamp(1, limit)
    };
    // A track toggle can change the available space by hundreds of pixels.
    // Don't spend the first frame after the toggle using the old row count.
    let lines = budget
      .get()
      .filter(|(mode, _)| *mode == compact)
      .map_or_else(|| target(height - px(110.)), |(_, lines)| lines);
    let content = if let Some(selected) = self.scene_target() {
      self.scene_panel(selected, lines, cx)
    } else {
      self.scene_gap_panel(lines, cx)
    };
    // Notes, history, and the export bar can all change the available space
    // without a window resize. Measure the outer panel so the number of rows
    // cannot affect its own budget.
    div()
      .relative()
      .flex_1()
      .min_h(px(0.))
      .flex()
      .flex_col()
      .overflow_hidden()
      .child(content)
      .child(
        canvas(
          |_, _, _| (),
          move |bounds, (), window, _| {
            let next = target(bounds.size.height);
            budget.set(Some((compact, next)));
            if next != lines {
              window.on_next_frame(|window, _| window.refresh());
            }
          },
        )
        .absolute()
        .inset_0()
        .size_full(),
      )
  }

  pub(super) fn scene_stack(
    &self,
    stage: &Stage,
    selected: &str,
    max_lines: usize,
    cx: &Context<Self>,
  ) -> Div {
    let state = &self.tape.layers;
    let all = state.show_all;
    let at = self.scene_time();
    let filter = self.layer_filter();
    let rows = monitored_rows(stage, at, all, filter);
    let n = rows
      .iter()
      .filter(|r| r.active && !r.hidden && !r.behind)
      .count();
    let label = if all {
      format!("All · {}", rows.len())
    } else if n != rows.len() {
      format!("Layers · {n}/{}", rows.len())
    } else {
      format!("Layers · {n}")
    };
    let switch = icon_button(
      "scene-index",
      Icon::List,
      all,
      if all {
        "Show only layers at the playhead"
      } else {
        "Show all placements, including other times"
      },
    );
    let header = line()
      .h(px(34.))
      .child(
        measured(
          self,
          "scene-back",
          icon_button("scene-back", Icon::Back, false, "Return to V1 inspector"),
        )
        .on_click(cx.listener(|v, _, _, cx| v.exit_scene_panel(cx))),
      )
      .child(info(label).id("scene-stack-count").tooltip(hint(if all {
        "All placements in track order".to_string()
      } else {
        format!("{n} visible of {} layers at the playhead", rows.len())
      })))
      .children(self.pick_button(cx))
      .child(
        measured(self, "scene-index", switch).on_click(cx.listener(|v, _, _, cx| {
          v.tape.layers.show_all = !v.tape.layers.show_all;
          v.tape.layers.reveal.set(None);
          cx.notify()
        })),
      )
      .child(
        measured(
          self,
          "scene-camera",
          icon_button(
            "scene-camera",
            Icon::Camera,
            selected == "camera",
            "Inspect scene camera",
          ),
        )
        .on_click(cx.listener(|v, _, w, cx| v.select_layer("camera".into(), w, cx))),
      );
    let lines = rows.len().min(max_lines);
    let target = rows
      .iter()
      .position(|r| r.id() == selected)
      .map(|i| (i, lines));
    if state.reveal.replace(target) != target
      && let Some((i, _)) = target
    {
      state.list.scroll_to_item(i)
    }
    let mut stack = div()
      .id("layer-list")
      .flex_none()
      .h(px(LAYER_ROW * lines as f32))
      .overflow_y_scroll()
      .track_scroll(&state.list)
      .bg(rgb(BASE));
    for (i, row) in rows.iter().enumerate() {
      let id = row.id().to_owned();
      let mut color = ACCENT;
      let mut hidden = filter.track_hidden("primary", stage.primary.hidden);
      let mut muted = false;
      let mut seek = None;
      let mut timing = String::new();
      let (label, tip) = if let Some((t, p)) = row.layer {
        color = layer_color(p);
        hidden = filter.placement_hidden(p);
        muted = filter.track_hidden(&t.id, t.hidden);
        if !row.active {
          seek = Some(p.start_ms)
        }
        if all {
          timing = format_time(p.start_ms)
        } else if let Source::Sequence { snapshot } = &p.source {
          timing = format!("r{}", snapshot.revision)
        } else if p.surface.world {
          timing = format!("Z {:+.2}", p.surface.pose_at(at - p.start_ms).z)
        }
        let tip = format!(
          "{} · {} – {}",
          self.layer_tip(p),
          format_time(p.start_ms),
          format_time(p.end_ms)
        );
        (self.layer_title(t, p).to_string(), tip)
      } else {
        timing = "All shots".into();
        let scope = "Inspect V1 across the entire timeline";
        self.primary_clip().map_or_else(
          || ("Primary".to_owned(), scope.to_owned()),
          |clip| {
            (
              clip.recording_name().to_owned(),
              format!("{scope}\n{}", clip.input_tip()),
            )
          },
        )
      };
      let track_action = self.track_visibility_action(i, row, cx);
      if muted && track_action.is_none() {
        timing = "Track off".into()
      } else if row.hidden && !hidden && !muted {
        timing = "0%".into()
      }
      if row.behind && !row.hidden {
        timing = "Behind".into()
      }
      let reachable = seek.is_none_or(|ms| ms < self.tape.duration());
      if !reachable {
        timing = "Past end".into();
      }
      let tint = if row.hidden || row.behind || !row.active {
        MUTED
      } else {
        color
      };
      let visit = id.clone();
      let button = div()
        .id(("scene-item", i))
        .role(gpui::Role::Button)
        .aria_label(tip.clone())
        .tooltip(hint(tip))
        .flex()
        .flex_1()
        .min_w(px(0.))
        .gap_1()
        .items_center()
        .when(reachable, |b| b.cursor_pointer())
        .h_full()
        .child(
          div()
            .text_size(px(10.))
            .w(px(21.))
            .text_color(rgb(tint))
            .child(format!("V{}", row.number)),
        )
        .child(
          info(label).text_color(rgb(if row.hidden || row.behind || !row.active {
            MUTED
          } else {
            TEXT
          })),
        )
        .child(
          div()
            .flex_none()
            .text_size(px(10.))
            .text_color(rgb(tint))
            .child(timing),
        )
        .when(reachable, |b| {
          b.on_click(cx.listener(move |v, _, w, cx| {
            if let Some(at) = seek {
              v.seek_tape(at, 0., cx)
            }
            v.select_layer(visit.clone(), w, cx)
          }))
        });
      let button = if i == 0 {
        measured(self, "scene-first", button)
      } else {
        button
      };
      let button = if row.number == 1 {
        measured(self, "scene-v1", button)
      } else {
        button
      };
      stack = stack.child(
        line()
          .h(px(LAYER_ROW))
          .pl(px(3.))
          .gap(px(3.))
          .border_l_2()
          .border_color(rgb(if row.active && !row.hidden && !row.behind {
            color
          } else {
            BASE
          }))
          .hover(|d| d.bg(rgb(RAISED)))
          .when(id == selected, |r| r.bg(rgb(SELECTED)))
          .child(self.scene_eye(i, row, stage, cx))
          .child(button)
          .children(track_action),
      );
    }
    div()
      .relative()
      .flex_none()
      .child(header)
      .child(stack)
      .child(workspace::scroll_indicator(&state.list))
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn stack_and_selection_follow_exact_cuts_without_reusing_an_inactive_layer() {
    let layer = |id: &str, start: u64, end: u64| json!({"id":id,"start_ms":start,"end_ms":end,"source":{"kind":"clip","clip_id":id}});
    let mut stage:Stage=serde_json::from_value(json!({"tracks":[
      {"id":"base","placements":[layer("one",0,900)]},
      {"id":"overlay","placements":[layer("two",0,300),layer("three",300,600),layer("four",800,900)]},
      {"id":"top","hidden":true,"placements":[layer("five",0,900)]}
    ]})).unwrap();
    let mut selection = Selection {
      open: true,
      selected: Some("two".into()),
      compared: Some("overlay".into()),
      ..Default::default()
    };
    assert_eq!(selection.target(Some(&stage), 299), "two");
    assert_eq!(selection.target(Some(&stage), 300), "three");
    assert_eq!(selection.target(Some(&stage), 600), "one");
    assert_eq!(selection.target(Some(&stage), 800), "four");
    let stack = rows(&stage, 300, false);
    assert!(stack[0].hidden);
    assert_eq!(
      stack.iter().map(Row::id).collect::<Vec<_>>(),
      ["five", "three", "one", "primary"]
    );
    assert_eq!(rows(&stage, 300, true).len(), 6);
    stage.tracks.remove(1);
    selection.refresh(Some(&stage));
    assert!(selection.compared.is_none());
    assert_eq!(selection.target(Some(&stage), 300), "one");
    stage.tracks[0].placements[0].surface.world = true;
    stage.tracks[0].placements[0].surface.pose.z = 2.;
    assert!(
      rows(&stage, 300, false)
        .iter()
        .any(|r| r.id() == "one" && r.behind)
    );
    assert_eq!(selection.target(Some(&stage), 300), "primary");
  }
}
