//! A temporary view over one displayed sample. Keep browsing independent
//! of how many times each recording occurs in the picture.
mod artwork;
use super::*;
use crate::library::frames::{Item, Outline, occurrence, row_height};
use crate::preview::{FrameInput, InputRole};
use gpui::ScrollStrategy;

struct RowLayout {
  width: f32,
  branches: bool,
  selected: Option<usize>,
}

impl Review {
  pub(super) fn frame_browser(&mut self, width: f32, cx: &mut Context<Self>) -> Div {
    let m = &self.model;
    let at = self.preview.monitor_slot(m);
    let held = at != m.current();
    let pair = m.reference.is_some();
    let inputs = self.preview.frame_inputs(m);
    let outline = self
      .library
      .frame_tree
      .outline(m, self.preview.inspected_cut(m), &inputs);
    let rows = outline.items.len();
    let branches = outline.items.iter().any(|i| i.nested > 0);
    let selected = outline.selected.and_then(|i| outline.line(i));
    self
      .library
      .frame_scroll
      .align(&inputs, &outline, at, branches);
    if self.library.frame_scroll.reveal_layer && !held && self.preview.ready(m) {
      if let Some(line) = selected {
        self
          .library
          .frame_scroll
          .handle
          .scroll_to_item(line, ScrollStrategy::Nearest);
      }
      self.library.frame_scroll.reveal_layer = false;
    }
    let original = self.original_button(true, cx);
    let buttons =
      usize::from(branches) + usize::from(selected.is_some()) + usize::from(original.is_some());
    let clock = elapsed(at);
    let (inset, gap, clock_size) = if width < 220. {
      (4., 2., 10.5)
    } else {
      (6., 3., 11.)
    };
    let timed = m.duration() > Time::ZERO;
    let clock_width = if timed {
      clock.len() as f32 * clock_size * 0.61
    } else {
      0.
    };
    let available = width - (24. + gap) * buttons as f32 - 2. * (inset + gap) - clock_width;
    let narrow = available < 61.;
    let mut title = row()
      .flex_none()
      .h(px(40.))
      .px(px(inset))
      .gap(px(gap))
      .border_b_1()
      .border_color(rgb(EDGE));
    if m.source.is_some() {
      let (name, time) = m
        .back_target()
        .map(|(id, time)| (m.label(id), time.map(elapsed)))
        .unwrap_or_else(|| ("Library".into(), None));
      let help = match &time {
        Some(t) => format!("Back to {name} at {t}"),
        None => format!("Back to {name}"),
      };
      let back = clickable("frame-back", help)
        .w_full()
        .h(px(29.))
        .gap(px(6.))
        .px_1()
        .rounded(px(5.))
        .hover(|s| s.bg(rgb(HOVER)))
        .child(Icon::Back.draw(MINT, 15.).flex_none())
        .child(strong(name, TEXT, 11.5))
        .child(space())
        .when_some(time, |r, time| r.child(mono(time, SOFT, 10.5).flex_none()))
        .on_click(cx.listener(|v, _, window, c| v.apply(Action::SourceBack {}, window, c)));
      title = title.child(self.trace_control("frame-back", div().min_w_0().flex_1().child(back)));
    } else {
      let label = match (pair, narrow) {
        (true, true) if available >= 49. => "B inputs",
        (true, true) => "B",
        (true, false) => "B · Inputs",
        (false, true) => "Inputs",
        (false, false) => "This frame",
      };
      title = if available < 39. && !pair {
        title.child(
          icons::hinted(
            row().child(Icon::FrameInputs.draw(MINT, 16.)),
            "frame-title",
            "Inputs in this frame",
          )
          .aria_label("Inputs in this frame")
          .flex_none(),
        )
      } else {
        title.child(strong(label, MINT, if narrow { 11.5 } else { 12. }))
      };
      title = title.child(space()).when(timed, |r| {
        r.child(mono(clock, if held { AMBER } else { SOFT }, clock_size).flex_none())
      });
    }
    if let Some(line) = selected {
      let key = "frame-locate";
      let locate = icon(
        key,
        Icon::Locate,
        "Show the selected layer in this frame",
        false,
      )
      .size(px(24.))
      .on_click(cx.listener(move |view, _, _, cx| {
        view
          .library
          .frame_scroll
          .handle
          .scroll_to_item_strict(line, ScrollStrategy::Center);
        cx.notify();
      }));
      title = title.child(self.trace_control(key, div().flex_none().child(locate)));
    }
    if branches {
      title = title.child(self.frame_disclosure(&outline, cx));
    }
    if let Some(original) = original {
      title = title.child(original);
    }
    let mut list = column().flex_1().overflow_hidden().p(px(6.));
    if rows == 0 {
      let message = if m.reference_only() || (pair && m.gap(false).is_some()) {
        "No working picture at this time."
      } else if !self.preview.ready(m) {
        "Waiting for the picture…"
      } else if self.preview.image(false).is_some_and(Result::is_err) {
        "Picture unavailable. Check the original in the library."
      } else {
        "No input at this time."
      };
      list = list.child(div().p_2().child(detail(message)));
    } else {
      let layout = RowLayout {
        width,
        branches,
        selected: outline.selected,
      };
      list = list.child(
        gpui::uniform_list(
          "frame-input-rows",
          rows,
          cx.processor(move |view, range: std::ops::Range<usize>, _, cx| {
            let inputs = view.preview.frame_inputs(&view.model);
            range
              .filter_map(|i| {
                let item = outline.items.get(i)?;
                view.input_row(&inputs, *item, i, &layout, cx)
              })
              .collect::<Vec<_>>()
          }),
        )
        .track_scroll(&self.library.frame_scroll.handle)
        .size_full(),
      );
    }
    column()
      .w(px(width))
      .flex_none()
      .bg(rgb(PANEL))
      .border_r_1()
      .border_color(rgb(DARK))
      .child(title)
      .child(list)
  }

  fn frame_disclosure(&self, outline: &Outline, cx: &mut Context<Self>) -> Div {
    let expand = outline.items.iter().any(|i| i.folded);
    let (glyph, help) = if expand {
      (Icon::Expand, "Expand all nested inputs in this view")
    } else {
      (Icon::Collapse, "Collapse nested inputs in this view")
    };
    let key = "frame-fold-all";
    let button = icon(key, glyph, help, false)
      .size(px(24.))
      .on_click(cx.listener(move |view, _, _, cx| {
        let m = &view.model;
        if let Some(subject) = m.source.as_ref().or(m.sequence.as_ref()) {
          view.library.frame_scroll.clear_bookmark();
          view.library.frame_tree.expand(subject, expand);
          view.library.frame_scroll.reveal_layer = m.selected_part().is_some();
          cx.notify();
        }
      }));
    self.trace_control(key, div().flex_none().child(button))
  }

  fn frame_chevron(
    &self,
    item: Item,
    line: usize,
    path: String,
    name: &str,
    cx: &mut Context<Self>,
  ) -> Div {
    let label = if item.folded { "Expand" } else { "Collapse" };
    let glyph = if item.folded { Icon::Arrow } else { Icon::Down };
    let help = format!("{label} {} inputs under {name}", item.nested);
    let key = format!("frame-fold-{}", item.row);
    let count = Count::All(item.nested).label(20.);
    let count_size = if count.len() > 3 { 8. } else { 9.5 };
    let control = clickable(SharedString::from(format!("fold{path}")), help)
      .w(px(20.))
      .h(px(34.))
      .flex_col()
      .justify_center()
      .gap(px(1.))
      .rounded(px(4.))
      .hover(|s| s.bg(rgb(HOVER)))
      .child(
        glyph
          .draw(if item.folded { TEXT } else { MINT }, 14.)
          .flex_none(),
      )
      .child(mono(count, if item.folded { SOFT } else { MINT }, count_size).flex_none())
      .on_click(cx.listener(move |view, _, _, cx| {
        let m = &view.model;
        if let Some(subject) = m.source.as_ref().or(m.sequence.as_ref()) {
          view.library.frame_scroll.clear_bookmark();
          view.library.frame_tree.toggle(subject, &path);
          if item.folded {
            // Reveal the first child without losing the row just opened.
            view
              .library
              .frame_scroll
              .handle
              .scroll_to_item(line + 1, ScrollStrategy::Nearest);
          }
          cx.notify();
        }
      }));
    self.trace_control(key, div().flex_none().child(control))
  }

  fn input_row(
    &self,
    rows: &[FrameInput],
    item: Item,
    line: usize,
    layout: &RowLayout,
    cx: &mut Context<Self>,
  ) -> Option<Div> {
    let index = item.row;
    let row_data = rows.get(index)?;
    let chosen = layout.selected == Some(index);
    let path = occurrence(rows, index);
    let m = &self.model;
    let id = &row_data.id;
    let entry = m.project.get(id).ok()?;
    let open = m.source.as_ref() == Some(id);
    let pictorial = crate::model::is_picture(&m.project, id);
    let (glyph, kind) = if crate::model::is_audio(&m.project, id) {
      (Icon::Music, "Audio")
    } else {
      kind(&entry.object)
    };
    let (name, context) = match &row_data.role {
      InputRole::Shot { placement } => {
        let slot = m
          .sequence
          .as_ref()
          .and_then(|id| m.project.shot_position(id, placement));
        let label = slot.map_or_else(|| "Shot".to_owned(), |i| format!("Shot {:02}", i + 1));
        let context = format!("{label} · {placement}");
        (label, context)
      }
      InputRole::Source => (kind.to_owned(), kind.to_owned()),
      InputRole::Layer { layer, name } => (
        name.clone().unwrap_or_else(|| layer.to_string()),
        format!("Layer · {layer}"),
      ),
      InputRole::Overlay { layer, name } => (
        name.clone().unwrap_or_else(|| "Overlay".into()),
        format!("Overlay · {layer}"),
      ),
      InputRole::Sound { placement } => ("Audio".into(), format!("Audio · {placement}")),
      InputRole::Motion { layer } => ("Motion".into(), format!("Motion · {layer}")),
      InputRole::Camera => ("Camera".into(), "Camera animation".into()),
      InputRole::Texture => ("Texture".into(), "Texture".into()),
      InputRole::Binding { binding } => ("Motion".into(), format!("Binding · {binding}")),
      InputRole::Table { pass } => ("LUT".into(), format!("Color table · {pass}")),
    };

    let mut parent = row_data.parent;
    let mut route = vec![entry.name.clone()];
    while let Some(i) = parent {
      let source = rows.get(i)?;
      route.push(m.label(&source.id));
      parent = source.parent;
    }
    route.reverse();
    let indent = (route.len().saturating_sub(1)).min(5) as f32;
    let time = row_data.at.map(elapsed);
    let mut tip = format!("{} · {context}", route.join("  ›  "));
    if let Some(time) = &time {
      tip.push_str(&format!(" · {time}"))
    }
    let key = format!("frame-input-{index}");
    let color = if !pictorial {
      BLUE
    } else if row_data.parent.is_none() {
      MINT
    } else {
      SOFT
    };
    let compact = layout.width < 220.;
    let dense = layout.branches;
    let tw = if compact {
      40.
    } else if dense {
      50.
    } else {
      58.
    };
    let outer = if dense { 3. } else { 5. };
    let gap = if dense { 5. } else { 7. };
    let pad = if compact { 3. } else { 6. };
    let gutter = if item.nested > 0 || dense && indent > 0. {
      20.
    } else {
      0.
    };
    let thumb = if pictorial {
      self.frame_artwork(row_data, &path, &entry.name, tw)
    } else {
      self.thumbnail(id, tw, tw * 0.6)
    };
    let named = matches!(
      &row_data.role,
      InputRole::Layer { name: Some(_), .. } | InputRole::Overlay { name: Some(_), .. }
    );
    let (heading, detail) = if named {
      tip.push_str(&format!(" · {name}"));
      let role = if matches!(row_data.role, InputRole::Overlay { .. }) {
        "Overlay"
      } else {
        kind
      };
      (name, role.to_owned())
    } else {
      (entry.name.clone(), name)
    };
    let detail = if compact && (named || matches!(row_data.role, InputRole::Source)) {
      match detail.as_str() {
        "Scene 3D" => "3D",
        "Scene 2D" => "2D",
        "Animation" => "Motion",
        other => other,
      }
    } else {
      &detail
    };
    let mark = if let Some(target) = self.frame_layer(rows, index) {
      let help = if let Some(parent) = &target.open {
        format!(
          "Inspect {heading} in {} at {}",
          m.label(&parent.id),
          elapsed(parent.at)
        )
      } else {
        format!("Show {heading} in the layer inspector")
      };
      let color = if chosen { MINT } else { SOFT };
      let token = m.status.token;
      let at = self.preview.monitor_slot(m);
      let button = clickable(SharedString::from(format!("inspect{}", target.path)), help)
        .w(px(19.))
        .h(px(17.))
        .justify_center()
        .rounded(px(3.))
        .bg(rgba(color << 8 | 0x18))
        .hover(|s| s.bg(rgb(DARK)))
        .child(Icon::Layers.draw(color, 14.))
        .on_click(cx.listener(move |v, _, w, c| {
          c.stop_propagation();
          let action = Action::InspectFrameLayer {
            token,
            at,
            row: index,
            path: target.path.clone(),
          };
          v.apply(action, w, c);
        }));
      self.trace_control(
        format!("frame-layer-{index}"),
        div().flex_none().child(button),
      )
    } else {
      div().flex_none().child(glyph.draw(color, 12.))
    };
    let title = row().w_full().gap(px(4.)).child(mark).child(strong(
      heading.clone(),
      if chosen || open && layout.selected.is_none() {
        MINT
      } else {
        TEXT
      },
      if compact { 11.5 } else { 12. },
    ));
    let size = if compact { 10. } else { 10.5 };
    let clock_width = time
      .as_ref()
      .map_or(0., |s| s.len() as f32 * size * 0.61 + 6.);
    let room = layout.width - 13. - indent * pad - gutter - outer * 2. - tw - gap - clock_width;
    let context = self
      .frame_change(rows, index, detail, room, cx)
      .unwrap_or_else(|| txt(detail.to_owned(), color, 10.5));
    let detail = row()
      .w_full()
      .gap(px(3.))
      .child(context)
      .child(space())
      .when_some(time, |r, t| r.child(mono(t, SOFT, size).flex_none()));
    let caption = column()
      .flex_1()
      .gap(px(if dense { 1. } else { 3. }))
      .child(title)
      .child(detail);
    let taking = matches!(row_data.role, InputRole::Shot { .. });
    // Element identity follows the occurrence even if sibling rows move.
    let row_id = SharedString::from(format!("open{path}"));
    let content = if open {
      icons::hinted(row(), row_id, tip.clone())
        .aria_label(tip)
        .bg(rgb(if layout.selected.is_some() {
          RAISED
        } else {
          SELECTED
        }))
    } else {
      let action = Action::InspectFrameInput {
        row: index,
        id: id.clone(),
        at: None,
      };
      clickable(row_id, format!("Open {tip}"))
        .hover(|s| s.bg(rgb(HOVER)))
        .on_click(cx.listener(move |v, _, window, c| v.apply(action.clone(), window, c)))
    };
    let content = content
      .w_full()
      .h_full()
      .flex_none()
      .px(px(outer))
      .gap(px(gap))
      .rounded(px(5.))
      .when(taking, |r| r.bg(rgb(RAISED)))
      .when(chosen, |r| r.bg(rgb(SELECTED)))
      .child(self.trace_control(key, div().flex_none().child(thumb)))
      .child(caption);
    let mut line_box = row()
      .w_full()
      .h(px(row_height(dense)))
      .pb(px(2.))
      .pl(px(indent * pad));
    if item.nested > 0 {
      line_box = line_box.child(self.frame_chevron(item, line, path.clone(), &heading, cx));
    } else if dense && indent > 0. {
      line_box = line_box.child(div().w(px(20.)).flex_none());
    }
    let line_box = line_box.child(div().min_w_0().flex_1().h_full().child(content));
    Some(
      self
        .library
        .frame_scroll
        .track(line_box, path, self.preview.monitor_slot(m), line, dense),
    )
  }
}
