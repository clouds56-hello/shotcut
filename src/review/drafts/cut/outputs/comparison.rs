//! Match a verified local render to the revision that produced it.
//! The historical tape owns the reference. Returning to work drops both.
use super::*;
use crate::{
  library::format_time,
  review::{
    ACCENT, BASE, BORDER, Icon, MUTED, RAISED, TEXT, drafts, hint, icon_button, player_message,
    still_image,
  },
  timing::Timeline,
};
use gpui::{Div, RenderImage, div, prelude::*, px, rgb};
use std::sync::Arc;

pub(in crate::review) struct OutputComparison {
  id: u64,
  revision: u64,
  output: String,
  clock: render::clock::Output,
  view: View,
  file: Poster,
  plan: render::Plan,
}

impl OutputComparison {
  pub(super) fn new(saved: &Entry) -> Result<Self> {
    ensure!(
      saved.timeline_matches == Some(true) && saved.file_status == Local::QuickMatch,
      "Compare requires a matching revision and a verified local file. Preview the input revision instead."
    );
    let file = saved
      .poster
      .clone()
      .context("The local render is unavailable.")?;
    let path = file
      .path()
      .context("The local render changed. Reload Renders.")?;
    let source = 0..saved.clock.end - saved.clock.start;
    let timeline = Timeline::identity(std::iter::once(source.clone()));
    let shot = render::Shot {
      id: "output".into(),
      path,
      source,
      audio: false,
      still: file.frame,
      guides: vec![],
    };
    let plan = render::Plan {
      shots: vec![shot],
      timeline,
      music: None,
      recipe: Default::default(),
      stack: Default::default(),
      lut_dir: PathBuf::new(),
    };
    Ok(Self {
      id: saved.output_id,
      revision: saved.revision,
      output: saved.output.clone(),
      clock: saved.clock,
      view: saved.view,
      file,
      plan,
    })
  }

  pub(in crate::review) fn contains(&self, at: u64) -> bool {
    self.clock.contains(at)
  }

  pub(in crate::review) fn grid(&self) -> render::clock::Grid {
    self.clock.grid()
  }

  pub(in crate::review) fn reference(&self) -> drafts::Reference {
    drafts::Reference::output(self.plan.clone(), self.clock, self.file.clone())
  }

  pub(in crate::review) fn state(&self, at: u64, pending: bool, ready: bool) -> Value {
    let sample = self.clock.sample(at);
    let local = sample.map(|_| at - self.clock.start);
    let status = if local.is_none() {
      "outside"
    } else if pending {
      "pending"
    } else if ready {
      "ready"
    } else {
      "unavailable"
    };
    json!({
      "output_id":self.id,"revision":self.revision,"output":self.output,
      "start_ms":self.clock.start,"end_ms":self.clock.end,"view":self.view,
      "file_ms":local,"frame_grid":self.clock.sampling,"file_frame_ms":sample.map(|s|s.file_ms),
      "frame_index":sample.map(|s|s.index),"frame_count":self.clock.frame_count(),
      "sample_ms":sample.map(|s|s.sequence_ms),"status":status
    })
  }

  pub(in crate::review) fn surface(
    &self,
    v: &Review,
    at: u64,
    current: Option<&Arc<RenderImage>>,
    saved: Option<&Arc<RenderImage>>,
    error: Option<&str>,
    cx: &Context<Review>,
  ) -> Div {
    let sample = self.clock.sample(at);
    let inside = sample.is_some();
    let file_label = match sample {
      Some(t) if !self.file.frame => format!(
        "File · {}/{} · {} · {}",
        t.index + 1,
        self.clock.frame_count(),
        self.output,
        format_time(t.file_ms)
      ),
      _ => format!("File · {}", self.output),
    };
    let caption = |key: &'static str, text: String| {
      div()
        .id(key)
        .flex_1()
        .min_w(px(0.))
        .truncate()
        .text_ellipsis_middle()
        .tooltip(hint(text.clone()))
        .child(text)
    };
    let pane = |header: Div, body: Div| {
      div()
        .flex()
        .flex_col()
        .flex_1()
        .min_w(px(0.))
        .h_full()
        .bg(rgb(BASE))
        .child(header)
        .child(
          div()
            .flex_1()
            .min_h(px(0.))
            .relative()
            .overflow_hidden()
            .child(body),
        )
    };
    let header = || {
      div()
        .flex()
        .flex_none()
        .items_center()
        .h(px(26.))
        .px_2()
        .gap_1()
        .text_size(px(11.))
        .text_color(rgb(TEXT))
        .bg(rgb(RAISED))
    };
    let file_header = header()
      .child(caption("output-local-file", file_label))
      .when(inside, |bar| bar.children(v.difference_button(cx)));
    let file_body = if !inside {
      let at = self.clock.start;
      let label = if self.file.frame {
        "Go to saved frame"
      } else {
        "Go to render start"
      };
      let jump = icon_button("output-start", Icon::StartOnCut, false, label)
        .relative()
        .on_click(cx.listener(move |v, _, _, cx| v.seek_tape(at, 0., cx)));
      #[cfg(feature = "visual-tests")]
      let jump = jump.child(v.measure_monitor("output-start"));
      div()
        .size_full()
        .flex()
        .items_center()
        .justify_center()
        .gap_2()
        .text_sm()
        .text_color(rgb(MUTED))
        .child(jump)
        .child(format!("{label} · {}", format_time(at)))
    } else if let Some(e) = error {
      player_message(e.to_owned())
    } else if let Some(image) = saved {
      v.layer_picture(still_image(image.clone()), false, cx)
    } else if current.is_some() {
      player_message("Render unavailable. Check the local file in Renders.")
    } else {
      player_message("Preparing render…")
    };
    let back = icon_button(
      "output-compare-return",
      Icon::Back,
      false,
      "Return to the working cut",
    )
    .w(px(23.))
    .h(px(23.))
    .relative()
    .on_click(cx.listener(|v, _, window, cx| {
      if let Some(id) = v.tape.sequence_id.clone() {
        v.history_click(&id, Action::Resume {}, cx);
        if v.tape.historical.is_none() {
          v.close_outputs(cx);
        }
        v.focus_player(window, cx);
      }
    }));
    #[cfg(feature = "visual-tests")]
    let back = back.child(v.measure_monitor("output-compare-return"));
    let program_header = header()
      .text_color(rgb(ACCENT))
      .child(caption(
        "output-revision",
        format!(
          "r{} · {} · {}",
          self.revision,
          studio::monitor_label(v.monitor_view()),
          format_time(sample.map_or(at, |s| s.sequence_ms))
        ),
      ))
      .child(back);
    let program_body = match (error, current) {
      (Some(e), _) => player_message(e.to_owned()),
      (_, Some(image)) => v.layer_picture(still_image(image.clone()), true, cx),
      _ => player_message("Preparing revision…"),
    };
    div()
      .absolute()
      .inset_0()
      .flex()
      .gap(px(1.))
      .bg(rgb(BORDER))
      .child(pane(file_header, file_body))
      .child(pane(program_header, program_body))
  }
}

impl Review {
  pub(in crate::review) fn output_comparison(&self) -> Option<&OutputComparison> {
    let pair = self.tape.output_comparison.as_deref()?;
    (self.tape.historical == Some(pair.revision)
      && self.monitor_view() == pair.view
      && self.preview.is_some()
      && !self.comparison.active()
      && !self.comparing_versions()
      && self.layer_comparison().is_none())
    .then_some(pair)
  }
}
