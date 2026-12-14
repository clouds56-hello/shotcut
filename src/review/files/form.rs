//! A form holds a snapshot of the marked interval while the reviewer
//! navigates or the agent changes other tabs.
use super::{create::NewClip, *};
use crate::library::ImageQuality;
use gpui::{Focusable, KeyDownEvent, ObjectFit, img};
use serde_json::{Value, json};

pub(super) struct Form {
  range: Range<u64>,
  last_frame_ms: u64,
  description: Entity<SearchInput>,
  reason: Entity<SearchInput>,
  score: Option<u8>,
  pub pending: bool,
  pub error: Option<String>,
}

impl Form {
  fn new(
    range: Range<u64>,
    last_frame_ms: u64,
    description: Option<String>,
    quality: Option<ImageQuality>,
    cx: &mut Context<Review>,
  ) -> Self {
    let field = |id, placeholder, value: String, cx: &mut Context<Review>| {
      cx.new(|cx| {
        let mut input = SearchInput::field(id, placeholder, cx);
        input.set_text(value, cx);
        input
      })
    };
    Self {
      range,
      last_frame_ms,
      description: field(
        "clip-description",
        "Describe the action",
        description.unwrap_or_default(),
        cx,
      ),
      score: quality.as_ref().map(|q| q.score),
      reason: field(
        "clip-quality-reason",
        "Focus, framing, motion…",
        quality.map(|q| q.reason).unwrap_or_default(),
        cx,
      ),
      pending: false,
      error: None,
    }
  }

  pub(super) fn state(&self, cx: &App) -> Value {
    json!({"start_ms":self.range.start,"end_ms":self.range.end,"last_frame_ms":self.last_frame_ms,"score":self.score,
      "has_description":!self.description.read(cx).query().trim().is_empty(),
      "has_reason":!self.reason.read(cx).query().trim().is_empty(),
      "pending":self.pending,"error":self.error})
  }

  fn input(&self, name: &str, cx: &App) -> Result<NewClip, String> {
    let description = self.description.read(cx).query().trim();
    let reason = self.reason.read(cx).query().trim();
    if description.is_empty() {
      return Err("Describe the action in this clip.".into());
    }
    let score = self.score.ok_or("Choose an image quality score.")?;
    if reason.is_empty() {
      return Err("Add a reason for the score.".into());
    }
    Ok(NewClip {
      source_file: Some(name.to_owned()),
      start_ms: Some(self.range.start),
      end_ms: Some(self.range.end),
      clip_id: None,
      source_collection: None,
      description: description.into(),
      image_quality: ImageQuality {
        score,
        reason: reason.into(),
      },
      time_points: vec![],
      editorial_note: None,
    })
  }
}

impl Browser {
  pub(in crate::review) fn has_form(&self) -> bool {
    self.form().is_some()
  }

  pub(super) fn form(&self) -> Option<&Form> {
    self.forms.get(&self.selected()?.name)
  }

  pub(in crate::review) fn composing(&self, cx: &App) -> bool {
    self
      .form()
      .is_some_and(|f| f.description.read(cx).is_composing() || f.reason.read(cx).is_composing())
  }
}

impl Review {
  pub(super) fn compose_clip(
    &mut self,
    description: Option<String>,
    quality: Option<ImageQuality>,
    window: &mut Window,
    cx: &mut Context<Self>,
  ) -> Result<(), String> {
    if !self.files.active()
      || !self.snapshot.ready
      || self.loading
      || self.scrub.is_some()
      || self.snapshot.seeking
      || self.files.composing(cx)
    {
      return Err("Open a recording and wait for its frame.".into());
    }
    let name = self
      .files
      .selected()
      .ok_or("Choose a recording.")?
      .name
      .clone();
    if let Some(form) = self.files.form() {
      if form.pending || description.is_some() || quality.is_some() {
        return Err("Finish the existing clip form first.".into());
      }
    } else {
      let range = self
        .selection()
        .ok_or("Mark a range before creating a clip.")?;
      if let Some(i) = self.clip_at_marks() {
        return Err(format!(
          "This range is already saved as {}.",
          self.library.clips[i].segment_id
        ));
      }
      if description
        .as_ref()
        .is_some_and(|s| s.contains(['\n', '\r', '\0']))
        || quality
          .as_ref()
          .is_some_and(|q| !(1..=5).contains(&q.score) || q.reason.contains(['\n', '\r', '\0']))
      {
        return Err("Use single-line fields and a score from 1 to 5.".into());
      }
      let last = self
        .player
        .as_ref()
        .ok()
        .and_then(|p| p.last_frame_start(&range))
        .ok_or("Video track unavailable.")?;
      self.files.forms.insert(
        name.clone(),
        Form::new(range, last, description, quality, cx),
      );
    }
    self.transport(transport::Transport::Stop, window, cx);
    self.set_panels(None, Some(true));
    cx.focus_view(&self.files.forms[&name].description, window);
    cx.notify();
    Ok(())
  }

  pub(super) fn seek_form_frame(
    &mut self,
    edge: marks::Mark,
    cx: &mut Context<Self>,
  ) -> Result<(), String> {
    let form = self.files.form().ok_or("Open a clip form first.")?;
    let at = match edge {
      marks::Mark::In => form.range.start,
      marks::Mark::Out => form.last_frame_ms,
    };
    self.seek_file(at, cx)
  }

  pub(super) fn save_clip_form(
    &mut self,
    window: &mut Window,
    cx: &mut Context<Self>,
  ) -> Result<Value, String> {
    let name = self
      .files
      .selected()
      .ok_or("Open a recording.")?
      .name
      .clone();
    let form = self.files.form().ok_or("Open a clip form first.")?;
    if form.pending || self.files.composing(cx) {
      return Err("Finish entering text or wait for the clip to save.".into());
    }
    let input = form.input(&name, cx)?;
    let result = self.create_clip(input, true, cx)?;
    if let Some(form) = self.files.forms.get_mut(&name) {
      form.pending = true;
      form.error = None;
    }
    self.focus_player(window, cx);
    Ok(result)
  }

  pub(super) fn cancel_clip_form(
    &mut self,
    window: &mut Window,
    cx: &mut Context<Self>,
  ) -> Result<(), String> {
    if self.files.form().is_none_or(|f| f.pending) || self.files.composing(cx) {
      return Err("No editable clip form is open.".into());
    }
    if let Some(name) = self.files.selected().map(|f| f.name.clone()) {
      self.files.forms.remove(&name);
    }
    self.focus_player(window, cx);
    cx.notify();
    Ok(())
  }

  fn submit_clip(&mut self, window: &mut Window, cx: &mut Context<Self>) {
    if let Err(message) = self.save_clip_form(window, cx)
      && let Some(name) = self.files.selected().map(|f| f.name.clone())
      && let Some(form) = self.files.forms.get_mut(&name)
    {
      form.error = Some(message);
      cx.notify();
    }
  }

  pub(super) fn clip_form_key(
    &mut self,
    event: &KeyDownEvent,
    window: &mut Window,
    cx: &mut Context<Self>,
  ) -> bool {
    let Some(form) = self.files.form() else {
      return false;
    };
    let first = form
      .description
      .read(cx)
      .focus_handle(cx)
      .is_focused(window);
    let last = form.reason.read(cx).focus_handle(cx).is_focused(window);
    if !first && !last {
      let key = &event.keystroke;
      let form_visible = self.panel_layout(window.viewport_size().width).inspector > 0;
      if !form_visible
        || self
          .file_search
          .read(cx)
          .focus_handle(cx)
          .is_focused(window)
        || !(key.key == "escape" || (key.key == "enter" && key.modifiers.platform))
      {
        return false;
      }
    }
    if event.is_held || self.files.composing(cx) {
      return true;
    }
    match event.keystroke.key.as_str() {
      "escape" => {
        let _ = self.cancel_clip_form(window, cx);
      }
      "enter" if first && !event.keystroke.modifiers.platform => {
        cx.focus_view(&form.reason, window)
      }
      "enter" => self.submit_clip(window, cx),
      "tab" => cx.focus_view(
        if first {
          &form.reason
        } else {
          &form.description
        },
        window,
      ),
      _ => return true,
    }
    cx.stop_propagation();
    true
  }

  pub(super) fn open_marked_clip(&mut self, window: &mut Window, cx: &mut Context<Self>) {
    if self.snapshot.seeking || !self.snapshot.ready || self.files.saving() {
      return;
    }
    if self.files.form().is_none()
      && let Some(index) = self.clip_at_marks()
    {
      let result = self.clip_from_file(index, cx);
      self.finish_navigation(result, window, cx);
    } else {
      let _ = self.compose_clip(None, None, window, cx);
    }
  }

  pub(super) fn new_clip_button(&self, cx: &Context<Self>) -> Stateful<Div> {
    let active = self.files.form().is_some();
    let enabled =
      (active || self.selection().is_some()) && !self.snapshot.seeking && !self.files.saving();
    let existing = !active && self.clip_at_marks().is_some();
    let icon = if existing {
      Icon::OpenVersion
    } else {
      Icon::NewClip
    };
    let label = if active {
      "Resume new clip    ⌥B"
    } else if existing {
      "Open marked clip in Clips    ⌥B"
    } else if self.selection().is_none() {
      "Mark a range to create a clip    I / O"
    } else {
      "Create a clip from marks    ⌥B"
    };
    icon_button("new-file-clip", icon, active, label).when_else(
      enabled,
      |b| b.on_click(cx.listener(|v, _, w, cx| v.open_marked_clip(w, cx))),
      |b| b.opacity(0.4).cursor_default(),
    )
  }

  fn form_boundaries(
    &self,
    form: &Form,
    file: &SourceFile,
    window: &Window,
    cx: &Context<Self>,
  ) -> Div {
    let frame_height = if window.viewport_size().height < px(640.) {
      52.
    } else {
      82.
    };
    let generation = self.media_generation;
    let tile = |id: &'static str, edge: marks::Mark, at, icon: Icon, label: &'static str| {
      let image = file
        .path
        .as_deref()
        .and_then(|path| self.thumbnails.file_frame(path, at, window, cx));
      let tip = format!("{} · {}", label, format_time(at));
      div()
        .id(id)
        .role(gpui::Role::Button)
        .aria_label(tip.clone())
        .tooltip(hint(tip))
        .flex_1()
        .min_w(px(0.))
        .flex()
        .flex_col()
        .rounded(px(3.))
        .overflow_hidden()
        .bg(rgb(BASE))
        .cursor_pointer()
        .border_1()
        .border_color(rgb(BORDER))
        .hover(|d| d.border_color(rgb(ACCENT)))
        .child(
          div()
            .h(px(frame_height))
            .w_full()
            .when_some(image, |d, image| {
              d.child(img(image).size_full().object_fit(ObjectFit::Contain))
            }),
        )
        .child(
          div()
            .flex()
            .items_center()
            .justify_center()
            .gap_1()
            .h(px(19.))
            .bg(rgb(RAISED))
            .child(icon.glyph(ACCENT).size(px(13.)))
            .child(timecode(format_time(at)).text_size(px(10.))),
        )
        .on_click(cx.listener(move |v, _, w, cx| {
          if v.media_generation == generation {
            let result = v.seek_form_frame(edge, cx);
            v.finish_navigation(result, w, cx);
          }
        }))
    };
    div()
      .flex()
      .w_full()
      .gap_1()
      .child(tile(
        "clip-first-frame",
        marks::Mark::In,
        form.range.start,
        Icon::MarkIn,
        "Show first frame",
      ))
      .child(tile(
        "clip-last-frame",
        marks::Mark::Out,
        form.last_frame_ms,
        Icon::MarkOut,
        "Show last included frame",
      ))
  }

  pub(super) fn clip_form_panel(&self, form: &Form, window: &Window, cx: &Context<Self>) -> Div {
    let file = self.files.selected().expect("form has a recording");
    let range = &form.range;
    let cancel = icon_button(
      "cancel-file-clip",
      Icon::Close,
      false,
      "Cancel new clip    Esc",
    )
    .on_click(cx.listener(|v, _, w, cx| {
      let _ = v.cancel_clip_form(w, cx);
    }));
    let save = icon_button(
      "save-file-clip",
      Icon::Save,
      true,
      "Save clip in Clips    ⌘Enter",
    )
    .on_click(cx.listener(|v, _, w, cx| v.submit_clip(w, cx)));
    let label = |text: &'static str| div().text_size(px(11.)).text_color(rgb(MUTED)).child(text);
    let header = section_header("New Clip").child(div().flex().items_center().gap_1().when_else(
      form.pending,
      |d| d.child(Icon::Pending.glyph(ACCENT)),
      |d| d.child(cancel).child(save),
    ));
    let panel = div().flex().flex_col().flex_1().min_h(px(0.)).child(header);
    if form.pending {
      return panel.child(div().p_3().child("Saving clip…"));
    }
    let rating = div()
      .flex()
      .w_full()
      .gap(px(3.))
      .children((1u8..=5).map(|score| {
        let selected = form.score == Some(score);
        let tip = format!("Image quality {score} of 5");
        button_base(("subclip-score", score as usize), score.to_string())
          .role(gpui::Role::Button)
          .aria_label(tip.clone())
          .tooltip(hint(tip))
          .flex_1()
          .h(px(25.))
          .bg(rgb(if selected { SELECTED } else { RAISED }))
          .text_color(rgb(if selected { ACCENT } else { TEXT }))
          .hover(|s| s.bg(rgb(BORDER)))
          .on_click(cx.listener(move |v, _, w, cx| {
            if let Some(name) = v.files.selected().map(|f| f.name.clone())
              && let Some(editor) = v.files.forms.get_mut(&name)
            {
              editor.score = Some(score);
              editor.error = None;
              cx.focus_view(&editor.reason, w);
              cx.notify();
            }
          }))
      }));
    panel.child(
      div()
        .id("clip-form")
        .overflow_y_scroll()
        .flex_1()
        .min_h(px(0.))
        .child(
          div()
            .flex()
            .flex_col()
            .gap(px(if window.viewport_size().height < px(640.) {
              4.
            } else {
              8.
            }))
            .p_2()
            .child(
              div()
                .flex()
                .gap_1()
                .items_center()
                .child(source_label(&file.name).flex_1())
                .child(
                  timecode(format_time(range.end - range.start))
                    .text_size(px(11.))
                    .text_color(rgb(ACCENT)),
                ),
            )
            .child(self.form_boundaries(form, file, window, cx))
            .child(label("Description"))
            .child(form.description.clone())
            .child(label("Image quality"))
            .child(rating)
            .child(label("Reason for rating"))
            .child(form.reason.clone())
            .when_some(form.error.as_ref(), |d, e| {
              d.child(div().text_color(rgb(TRANSITION)).child(e.clone()))
            }),
        ),
    )
  }

  pub(super) fn clip_creation_notice(&self, file: &SourceFile, cx: &Context<Self>) -> Option<Div> {
    let job = self
      .files
      .creation
      .as_ref()
      .filter(|job| job.source_file == file.name)?;
    let bar = div()
      .flex_none()
      .flex()
      .gap_2()
      .items_center()
      .min_h(px(32.))
      .px_2()
      .bg(rgb(SELECTED));
    if job.pending {
      return Some(bar.child(Icon::Pending.glyph(ACCENT)).child("Saving clip…"));
    }
    if let Some(error) = &job.error {
      return Some(bar.bg(rgb(0x492d24)).child(error.clone()));
    }
    let i = self.linked_index(&job.clip_id).ok()?;
    let clip = &self.library.clips[i];
    if self
      .files
      .marked_range(file)
      .is_some_and(|r| r.start != clip.start_ms || r.end != clip.end_ms)
    {
      return None;
    }
    let generation = self.media_generation;
    Some(
      bar
        .child(Icon::Check.glyph(ACCENT))
        .child(div().flex_1().child("Clip saved"))
        .child(
          icon_button(
            "open-saved-clip",
            Icon::OpenVersion,
            false,
            "Open saved clip in Clips",
          )
          .on_click(cx.listener(move |v, _, w, cx| {
            if v.media_generation == generation {
              let result = v.clip_from_file(i, cx);
              v.finish_navigation(result, w, cx);
            }
          })),
        ),
    )
  }
}
