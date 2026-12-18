//! Inspect a narrow input without touching the transport.
//! Resolve time and source from the current cut only when the pointer rests.
use super::*;
use gpui::WeakEntity;

pub(super) const SHOT_ACTIONS: &str =
  "Drag to reorder or click to select    ⌥← / ⌥→\nRight-click to find the source in the Media Pool";

pub(super) fn compact(width: f32, mode: crate::session::TimelineThumbnails) -> bool {
  width < 96. && mode != crate::session::TimelineThumbnails::None
}

#[derive(Clone)]
pub(super) enum Input {
  Shot { row: usize, handle: bool },
  Layer { track: usize, id: String },
}

struct Preview {
  review: WeakEntity<Review>,
  input: Input,
}

impl Render for Preview {
  fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
    let Some(editor) = self.review.upgrade() else {
      return div();
    };
    let v = editor.read(cx);
    if v.preview.is_none() || v.transport_rate() != 0. || v.tape.dragging() || v.scrub.is_some() {
      return div();
    }
    let scene = v.tape.recipe.scene.as_deref();
    let mut hold = None;
    let (title, source, start, end, hidden, frame, poster_time) = match &self.input {
      Input::Shot { row, .. } => {
        let Some(&key) = v.visible.get(*row) else {
          return div();
        };
        let timing = v.tape.timing();
        if v.tape.shot_range(*row).is_none() {
          return div();
        }
        let span = timing.placement_range(*row);
        let clip = v.clip_at(key);
        let at = timing.source_ms(*row, span.start + (span.end - span.start) / 2);
        let frame = v
          .thumbnails
          .clip_frame(v.source_dir.as_deref(), clip, at, window, cx);
        (
          format!("V1 · {:02} · {}", row + 1, v.shot_id(key)),
          format!("Clip · {}", clip.segment_id),
          span.start,
          span.end,
          scene.is_some_and(|s| s.primary.hidden),
          frame,
          None,
        )
      }
      Input::Layer { track, id } => {
        let Some(t) = scene.and_then(|s| s.tracks.get(*track)) else {
          return div();
        };
        let Some(p) = t.placements.iter().find(|p| &p.id == id) else {
          return div();
        };
        let end = p.end_ms.min(v.tape.duration());
        if p.start_ms >= end {
          return div();
        }
        hold = v.layer_hold(p);
        let at = p.start_ms + (end - p.start_ms) / 2;
        let key = v.layer_poster_key(p);
        let (poster_time, frame) = v
          .thumbnails
          .layer_poster(&key, at, 256., || v.layer_input(p), window, cx)
          .unzip();
        let name = if t.name.is_empty() { &t.id } else { &t.name };
        (
          format!("V{} · {name}", track + 2),
          scene::source_label(&p.source),
          p.start_ms,
          p.end_ms,
          t.hidden || p.surface.hidden,
          frame,
          poster_time,
        )
      }
    };
    let line = |text: String| {
      div()
        .min_w(px(0.))
        .truncate()
        .text_ellipsis_middle()
        .child(text)
    };
    div()
      .w(px(274.))
      .flex()
      .flex_col()
      .gap(px(2.))
      .p_2()
      .rounded(px(5.))
      .border_1()
      .border_color(rgb(BORDER))
      .bg(rgb(RAISED))
      .text_color(rgb(TEXT))
      .text_xs()
      .when_some(frame, |d, f| {
        let size = f.size(0);
        let height = (256. * size.height.0 as f32 / size.width.0.max(1) as f32).clamp(32., 144.);
        d.child(
          div()
            .relative()
            .w(px(256.))
            .h(px(height))
            .mb(px(3.))
            .overflow_hidden()
            .bg(rgb(BASE))
            .child(fitted_frame(f)),
        )
      })
      .child(
        div()
          .flex()
          .gap_1()
          .child(line(title).flex_1().text_color(rgb(ACCENT)))
          .when_some(poster_time, |d, ms| {
            d.child(
              div()
                .flex_none()
                .text_color(rgb(MUTED))
                .child(format!("Poster {}", format_time(ms))),
            )
          })
          .when(hidden, |d| {
            d.child(div().text_color(rgb(GOLD)).child("Hidden"))
          }),
      )
      .child(line(source))
      .child(div().text_color(rgb(MUTED)).child(format!(
        "{} – {}",
        format_time(start),
        format_time(end)
      )))
      .when_some(hold, |d, h| {
        d.child(
          div()
            .text_color(rgb(GOLD))
            .text_size(px(11.))
            .child(h.description()),
        )
      })
      .when(poster_time.is_some() && !v.comparison.active(), |d| {
        d.child(
          div()
            .text_color(rgb(MUTED))
            .text_size(px(11.))
            .child("Option-click to go to the poster"),
        )
      })
      .when(
        matches!(self.input, Input::Shot { handle: true, .. }),
        |d| {
          d.child(
            div()
              .mt_1()
              .pt_1()
              .border_t_1()
              .border_color(rgb(BORDER))
              .text_size(px(11.))
              .child(SHOT_ACTIONS),
          )
        },
      )
  }
}

pub(super) fn picture(
  review: WeakEntity<Review>,
  input: Input,
) -> impl Fn(&mut Window, &mut App) -> gpui::AnyView + 'static {
  move |_, cx| {
    cx.new(|_| Preview {
      review: review.clone(),
      input: input.clone(),
    })
    .into()
  }
}
