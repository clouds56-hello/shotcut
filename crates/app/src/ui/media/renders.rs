//! The file list stays a list of files. A numbered range can be selected
//! explicitly from its first row or by choosing a smaller contiguous subset.
use super::*;
use crate::media_files::RenderChoice;
use review_media::FrameRun;

impl Review {
  fn project_rate(&self) -> Time {
    self
      .model
      .sequence
      .as_ref()
      .and_then(|id| self.model.sequence_project().sequence(id).ok())
      .map_or_else(
        || Time::new(1, 24).unwrap(),
        |sequence| sequence.frame_duration,
      )
  }

  pub(super) fn suggested_run(&self, path: &str) -> Option<&FrameRun> {
    let files = &self.files;
    if files.progress().is_some() || !files.query.is_empty() || !files.selected.is_empty() {
      return None;
    }
    let runs = &files.listing.report.frame_runs;
    runs
      .binary_search_by(|group| group.path.as_str().cmp(path))
      .ok()
      .map(|i| &runs[i])
  }

  pub(super) fn run_button(&self, index: usize, run: &FrameRun, cx: &mut Context<Self>) -> Div {
    let group = run.clone();
    let label = format!(
      "Select {} PNGs as one render    {} – {}",
      run.count, run.path, run.last
    );
    let choose = clickable(("png-run", index), label)
      .size(px(25.))
      .justify_center()
      .rounded(px(5.))
      .bg(rgb(RAISED))
      .hover(|s| s.bg(rgb(SELECTED)))
      .child(Icon::Frames.draw(MINT, 16.))
      .on_click(cx.listener(move |v, _, _, c| {
        c.stop_propagation();
        v.files.choose_run(&group, v.project_rate());
        c.notify();
      }));
    self.trace_control(
      format!("png-run-{index}"),
      div().size(px(25.)).flex_none().child(choose),
    )
  }

  pub(super) fn render_toggle(
    &self,
    choice: &RenderChoice,
    enabled: bool,
    cx: &mut Context<Self>,
  ) -> Div {
    let grouped = choice.step.is_some();
    let action = if grouped {
      "Import as separate images"
    } else {
      "Use one moving PNG render"
    };
    let hint = format!(
      "{action}    {} to {}    Check the full SHA-256 of every render frame",
      choice.run.path, choice.run.last
    );
    let toggle = clickable("group-png", hint)
      .w_full()
      .h(px(25.))
      .gap_1()
      .child(check(grouped))
      .child(Icon::Frames.draw(if grouped { MINT } else { SOFT }, 15.))
      .child(strong("One render", if grouped { MINT } else { SOFT }, 12.))
      .when(enabled, |el| {
        el.on_click(cx.listener(move |v, _, _, c| {
          v.files.interpret((!grouped).then(|| v.project_rate()));
          c.notify();
        }))
      });
    self.trace_control("group-png", div().flex_1().min_w_0().child(toggle))
  }

  pub(super) fn render_rate(
    &self,
    choice: &RenderChoice,
    step: Time,
    enabled: bool,
    cx: &mut Context<Self>,
  ) -> Div {
    let mut setting = row().h(px(25.)).gap_1();
    let project = self.project_rate();
    let fps = sequences::frame_rate(step);
    for higher in [false, true] {
      let (id, glyph, action) = if higher {
        ("rate-up", Icon::Plus, "Increase render frame rate")
      } else {
        ("rate-down", Icon::Minus, "Decrease render frame rate")
      };
      let next = choice.neighbor(project, higher).filter(|_| enabled);
      let btn = if let Some(target) = next {
        let label = format!("{action} to {} fps", sequences::frame_rate(target));
        let button = icon(id, glyph, label, false)
          .size(px(24.))
          .on_click(cx.listener(move |v, _, _, c| {
            v.files.interpret(Some(target));
            c.notify();
          }));
        self.trace_control(id, div().size(px(24.)).flex_none().child(button))
      } else {
        row()
          .size(px(24.))
          .flex_none()
          .justify_center()
          .child(glyph.draw(DIM, 16.))
      };
      setting = setting.child(btn);
      if !higher {
        let hint = format!(
          "Use {} fps    Current rate {}/{} fps",
          sequences::frame_rate(project),
          step.scale(),
          step.ticks()
        );
        let rate = clickable("match-rate", hint)
          .justify_center()
          .size_full()
          .gap_1()
          .child(mono(format!("{fps} fps"), TEXT, 12.))
          .when(step != project, |s| s.child(Icon::Reset.draw(SOFT, 12.)))
          .when(enabled, |b| {
            b.on_click(cx.listener(move |v, _, _, c| {
              v.files.interpret(Some(project));
              c.notify();
            }))
          });
        setting =
          setting.child(self.trace_control("match-rate", div().flex_1().h_full().child(rate)));
      }
    }
    let length = step
      .times(choice.run.count as u64)
      .map(seconds)
      .unwrap_or_else(|_| "Too long".to_owned());
    column()
      .gap(px(1.))
      .child(
        row()
          .child(txt(choice.summary(), SOFT, 11.))
          .child(space())
          .child(mono(length, MINT, 11.)),
      )
      .child(setting)
  }
}
