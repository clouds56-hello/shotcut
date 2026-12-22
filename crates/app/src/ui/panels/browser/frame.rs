//! A temporary view over one displayed sample. Keep browsing independent
//! of how many times each recording occurs in the picture.
use super::*;
use crate::preview::{FrameInput, InputRole};

impl Review {
  pub(super) fn frame_browser(&self, width: f32, cx: &mut Context<Self>) -> Div {
    let m = &self.model;
    let at = self.preview.monitor_slot(m);
    let held = at != m.current();
    let pair = m.reference.is_some();
    let rows = self.preview.frame_inputs(m).len();
    let mut title = row()
      .flex_none()
      .h(px(40.))
      .px(px(8.))
      .gap(px(5.))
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
      let label = if pair { "B · Inputs" } else { "This frame" };
      title = title
        .child(strong(label, MINT, 12.))
        .child(space())
        .when(m.duration() > Time::ZERO, |r| {
          r.child(mono(elapsed(at), if held { AMBER } else { SOFT }, 11.).flex_none())
        });
    }
    if let Some(original) = self.original_button(true, cx) {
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
      list = list.child(
        gpui::uniform_list(
          "frame-input-rows",
          rows,
          cx.processor(move |view, range: std::ops::Range<usize>, _, cx| {
            let inputs = view.preview.frame_inputs(&view.model);
            range
              .filter_map(|i| view.input_row(&inputs, i, width, cx))
              .collect::<Vec<_>>()
          }),
        )
        .track_scroll(&self.library.frame_scroll)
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

  fn input_row(
    &self,
    rows: &[FrameInput],
    index: usize,
    width: f32,
    cx: &mut Context<Self>,
  ) -> Option<Div> {
    let row_data = rows.get(index)?;
    let m = &self.model;
    let id = &row_data.id;
    let entry = m.project.get(id).ok()?;
    let selected = m.source.as_ref() == Some(id);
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
    let indent = (route.len().saturating_sub(1)).min(3) as f32;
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
    let compact = width < 220.;
    let tw = if compact { 42. } else { 58. };
    let thumb = if pictorial {
      if let Some(at) = row_data.at {
        self.sample_thumbnail(id, at, tw, tw * 0.6)
      } else {
        self.inspector_thumbnail(id, tw, tw * 0.6)
      }
    } else {
      self.thumbnail(id, tw, tw * 0.6)
    };
    let title = row()
      .w_full()
      .gap(px(4.))
      .child(glyph.draw(color, 12.).flex_none())
      .child(strong(
        entry.name.clone(),
        if selected { MINT } else { TEXT },
        if compact { 11.5 } else { 12. },
      ));
    let detail = row()
      .w_full()
      .gap(px(3.))
      .child(txt(name, color, 10.5))
      .child(space())
      .when_some(time, |r, t| {
        r.child(mono(t, SOFT, if compact { 10. } else { 10.5 }).flex_none())
      });
    let caption = column().flex_1().gap(px(3.)).child(title).child(detail);
    let taking = matches!(row_data.role, InputRole::Shot { .. });
    let row_id = SharedString::from(key.clone());
    let content = if selected {
      icons::hinted(row(), row_id, tip.clone())
        .aria_label(tip)
        .bg(rgb(SELECTED))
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
      .px(px(5.))
      .gap(px(7.))
      .rounded(px(5.))
      .when(taking, |r| r.bg(rgb(RAISED)))
      .child(
        div()
          .flex_none()
          .ml(px(indent * if compact { 4. } else { 8. }))
          .child(thumb),
      )
      .child(caption);
    Some(self.trace_control(key, div().w_full().h(px(52.)).pb(px(2.)).child(content)))
  }
}
