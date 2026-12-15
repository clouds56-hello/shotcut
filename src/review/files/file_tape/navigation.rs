use super::*;

impl Review {
  pub(in crate::review::files) fn set_file_tape_window(
    &mut self,
    name: Option<&str>,
    zoom: Option<Zoom>,
    start_ms: Option<u64>,
    span_ms: Option<u64>,
    cx: &mut Context<Self>,
  ) -> Result<(), String> {
    let index = self
      .files
      .tape
      .index
      .as_ref()
      .filter(|t| t.duration > 0)
      .ok_or("Wait for a playable File Tape.")?;
    if self.scrub.is_some() || self.tape.dragging() {
      return Err("Finish dragging before changing the File Tape view.".into());
    }
    let mut view = self.projected_viewport();
    let position = self.file_tape_position();
    match (name, zoom, start_ms, span_ms) {
      (Some(_), None, None, None) | (None, Some(Zoom::Recording), None, None) => {
        let file = match name {
          Some(name) => self.files.find(name),
          None => self.files.selected,
        };
        let entry = file
          .and_then(|i| index.entry(i))
          .ok_or("Choose a recording on the File Tape.")?;
        view.focus(entry.span.start, entry.span.end);
      }
      (None, Some(Zoom::Fit), None, None) => view = Viewport::fit(index.duration),
      (None, Some(Zoom::ToggleFit), None, None) => {
        view = self
          .tape_zoom_return()
          .unwrap_or_else(|| Viewport::fit(index.duration));
      }
      (None, Some(Zoom::Center), None, None) => {
        view.center(position.ok_or("The current file is outside the tape.")?);
      }
      (None, Some(direction @ (Zoom::In | Zoom::Out)), None, None) => {
        let anchor = position
          .filter(|t| view.contains(*t))
          .map_or(0.5, |t| view.fraction(t));
        view.zoom(
          if matches!(direction, Zoom::In) {
            2.
          } else {
            0.5
          },
          anchor,
        );
      }
      (None, None, Some(start), span) if start < index.duration && span != Some(0) => {
        view.window_from(start, span.unwrap_or(view.span()));
      }
      _ => {
        return Err(
          "Use a filename, a File Tape zoom action, or a valid start and optional span.".into(),
        );
      }
    }
    self.set_tape_window(view, cx);
    Ok(())
  }

  pub(super) fn file_tape_zoom_bar(
    &self,
    width: f32,
    current: Option<usize>,
    cx: &Context<Self>,
  ) -> Div {
    let view = self.projected_viewport();
    let control = |id: &'static str, icon, action, tip: &'static str| {
      let button = if matches!(action, Zoom::ToggleFit) {
        self.fit_zoom_button(id, view, self.tape_zoom_return(), tip, "")
      } else {
        icon_button(id, icon, false, tip)
      };
      button
        .w(px(23.))
        .h(px(22.))
        .on_click(cx.listener(move |v, _, window, cx| {
          let _ = v.set_file_tape_window(None, Some(action), None, None, cx);
          v.focus_player(window, cx);
        }))
    };
    div()
      .flex()
      .items_center()
      .flex_none()
      .gap(px(2.))
      .when(view.duration() > Viewport::MIN_SPAN, |d| {
        d.child(
          self
            .playhead_locator(
              "file-tape-center",
              view,
              self.file_tape_position(),
              |v, w, cx| {
                let _ = v.set_file_tape_window(None, Some(Zoom::Center), None, None, cx);
                v.focus_player(w, cx);
              },
              cx,
            )
            .w(px(23.))
            .h(px(22.)),
        )
      })
      .when(width >= 620., |d| {
        d.child(control(
          "file-tape-out",
          Icon::ZoomOut,
          Zoom::Out,
          "Zoom out on File Tape",
        ))
      })
      .child(
        button("file-tape-recording", view.scale_label(), false)
          .px_1()
          .w(px(52.))
          .h(px(22.))
          .flex_none()
          .tooltip(hint(
            "Frame the loaded recording    Pinch or ⌥ scroll on File Tape to zoom",
          ))
          .when_else(
            current.is_some(),
            |b| {
              b.on_click(cx.listener(|v, _, w, cx| {
                let _ = v.set_file_tape_window(None, Some(Zoom::Recording), None, None, cx);
                v.focus_player(w, cx);
              }))
            },
            |b| b.opacity(0.45).cursor_default(),
          ),
      )
      .when(width >= 620., |d| {
        d.child(control(
          "file-tape-in",
          Icon::ZoomIn,
          Zoom::In,
          "Zoom in on File Tape",
        ))
      })
      .child(control(
        "file-tape-fit",
        Icon::Fit,
        Zoom::ToggleFit,
        "Show the entire File Tape",
      ))
  }
}
