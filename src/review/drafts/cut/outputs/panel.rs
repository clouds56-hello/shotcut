//! Keep completed outputs separate from the live render job. Each tab has
//! its own scroll position. Only fetch another page as it enters the list.
use super::*;
use crate::{
  library::format_time,
  review::{
    ACCENT, BASE, BORDER, Icon, MUTED, RAISED, SELECTED, TEXT, button, hint, icon_button, workspace,
  },
};
use gpui::{
  App, AppContext, Div, Entity, Stateful, UniformListScrollHandle, div, prelude::*, px, rgb,
  uniform_list,
};
use std::{cell::Cell, sync::Arc};

const BATCH: usize = 12;
const GOLD: u32 = 0xf2b76a;

pub(in crate::review::drafts::cut) struct Panel {
  pub(in crate::review::drafts::cut) selected: Option<(u64, u64)>,
  newer: bool,
  entries: Vec<Entry>,
  before: Option<u64>,
  invalid: usize,
  more: bool,
  failed: bool,
  pending: Cell<bool>,
  ticket: Arc<()>,
}

impl Panel {
  fn new() -> Self {
    Self {
      selected: None,
      newer: false,
      entries: vec![],
      before: None,
      invalid: 0,
      more: true,
      failed: false,
      pending: Cell::new(false),
      ticket: Arc::new(()),
    }
  }

  fn request(&self, id: &str, path: &Path, root: &Path, entity: &Entity<Review>, cx: &App) {
    if !self.more || self.failed || self.pending.replace(true) {
      return;
    }
    let ticket = self.ticket.clone();
    let file = path.to_owned();
    let root = root.to_owned();
    let id = id.to_owned();
    let before = self.before;
    let task = cx.background_spawn(async move { page(&file, &root, before, BATCH, true) });
    let weak = entity.downgrade();
    cx.spawn(async move |cx| {
      let result = task.await;
      let _ = weak.update(cx, |v, cx| {
        let Some(panel) = v
          .drafts
          .book
          .files
          .get_mut(&id)
          .and_then(|h| h.outputs.as_mut())
        else {
          return;
        };
        if !Arc::ptr_eq(&ticket, &panel.ticket) {
          return;
        }
        panel.pending.set(false);
        match result {
          Ok(batch) => {
            panel.entries.extend(batch.outputs);
            panel.invalid += batch.invalid;
            panel.before = batch.next_before_id;
            panel.more = panel.before.is_some();
          }
          Err(_) => panel.failed = true,
        }
        cx.notify();
      });
    })
    .detach();
  }
}

impl Review {
  fn visible_outputs(&self) -> Option<(&str, &History, &Panel)> {
    if self.preview.is_none()
      || self.comparing_versions()
      || self.comparison.active()
      || self.notes.open
      || !self.active_panels().inspector
      || self.active_panels().cinema
    {
      return None;
    }
    let id = self.tape.sequence_id.as_deref()?;
    let h = self.drafts.book.files.get(id)?;
    Some((id, h, h.outputs.as_ref()?))
  }

  pub(in crate::review) fn showing_outputs(&self) -> bool {
    self.visible_outputs().is_some()
  }

  pub(in crate::review) fn outputs_pending(&self) -> bool {
    self
      .visible_outputs()
      .is_some_and(|(_, _, panel)| panel.pending.get())
  }

  pub(in crate::review) fn output_history_state(&self) -> Value {
    let Some((id, _, panel)) = self.visible_outputs() else {
      return Value::Null;
    };
    json!({"sequence_id":id,"pending":panel.pending.get(),"failed":panel.failed,"more":panel.more,"invalid":panel.invalid,
      "loaded":panel.entries.len(),"newer":panel.newer,"selected":panel.selected.filter(|(_,rev)|Some(*rev)==self.tape.historical).map(|p|p.0)})
  }

  pub(in crate::review) fn close_outputs(&mut self, cx: &mut Context<Self>) {
    if let Some(id) = self.tape.sequence_id.as_deref()
      && let Some(h) = self.drafts.book.files.get_mut(id)
      && h.outputs.take().is_some()
    {
      self.studio.output_scrolls.remove(id);
      cx.notify();
    }
  }

  fn load_outputs(&mut self, id: &str, cx: &mut Context<Self>) {
    let Some(h) = self.drafts.book.files.get_mut(id) else {
      return;
    };
    self
      .studio
      .output_scrolls
      .insert(id.to_owned(), UniformListScrollHandle::default());
    let mut panel = Panel::new();
    panel.selected = h.outputs.as_ref().and_then(|p| p.selected);
    panel.request(id, &h.path, &self.clips_dir, &cx.entity(), cx);
    h.outputs = Some(panel);
    cx.notify();
  }

  pub(in crate::review) fn refresh_open_outputs(&mut self, id: &str, cx: &mut Context<Self>) {
    let Some(panel) = self
      .drafts
      .book
      .files
      .get_mut(id)
      .and_then(|h| h.outputs.as_mut())
    else {
      return;
    };
    // A completed background render must not scroll away from a reviewed
    // output or change the item under the pointer while browsing older rows.
    let scrolled = self
      .studio
      .output_scrolls
      .get(id)
      .is_some_and(|scroll| scroll.0.borrow().base_handle.offset().y < -px(0.5));
    if panel.selected.is_some() || scrolled {
      panel.newer = true;
      cx.notify();
    } else {
      self.load_outputs(id, cx);
    }
  }

  pub(in crate::review) fn outputs_button(
    &self,
    strip: bool,
    cx: &Context<Self>,
  ) -> Option<Stateful<Div>> {
    let id = self.tape.sequence_id.as_ref()?;
    if !self.drafts.book.contains(id) || self.comparison.active() || self.comparing_versions() {
      return None;
    }
    let key = if strip {
      "strip-outputs"
    } else {
      "output-history"
    };
    let item = icon_button(
      key,
      Icon::Outputs,
      false,
      "Browse renders, compare files and preview input revisions",
    )
    .w(px(24.))
    .h(px(23.));
    #[cfg(feature = "visual-tests")]
    let item = item.relative().child(self.measure_monitor(key));
    Some(item.on_click(cx.listener(|v, _, w, cx| {
      if let Some(id) = v.tape.sequence_id.clone() {
        v.notes.open = false;
        v.set_panels(None, Some(true));
        v.load_outputs(&id, cx);
        v.focus_player(w, cx);
      }
    })))
  }

  pub(in crate::review) fn outputs_panel(&self, cx: &Context<Self>) -> Option<Div> {
    let (id, h, panel) = self.visible_outputs()?;
    let scroll = self.studio.output_scrolls.get(id)?;
    let id = id.to_owned();
    let back = icon_button(
      "output-back",
      Icon::Back,
      false,
      "Close render history    Esc",
    )
    .w(px(23.))
    .h(px(23.));
    let refresh = icon_button(
      "output-refresh",
      Icon::Refresh,
      panel.newer,
      if panel.newer {
        "Show new renders and check local copies"
      } else {
        "Reload renders and check local copies"
      },
    )
    .w(px(23.))
    .h(px(23.))
    .relative()
    .when(panel.newer, |d| {
      d.child(
        div()
          .absolute()
          .right(px(1.))
          .top(px(1.))
          .size(px(6.))
          .rounded_full()
          .bg(rgb(GOLD)),
      )
    });
    #[cfg(feature = "visual-tests")]
    let (back, refresh) = (
      back.relative().child(self.measure_monitor("output-back")),
      refresh
        .relative()
        .child(self.measure_monitor("output-refresh")),
    );
    let header = div()
      .h(px(34.))
      .flex_none()
      .px_1()
      .bg(rgb(RAISED))
      .flex()
      .gap_1()
      .items_center()
      .child(back.on_click(cx.listener(|v, _, w, cx| {
        v.close_outputs(cx);
        v.focus_player(w, cx)
      })))
      .child(div().flex_1().min_w(px(0.)).truncate().child("Renders"))
      .when(self.tape.historical.is_some(), |bar| {
        let resume = button(
          "output-resume",
          if self.tape.historical == Some(h.active().head) {
            "Return to edit".to_owned()
          } else {
            format!("Return to r{}", h.active().head)
          },
          true,
        )
        .text_size(px(11.))
        .h(px(22.));
        #[cfg(feature = "visual-tests")]
        let resume = resume
          .relative()
          .child(self.measure_monitor("output-resume"));
        bar.child(resume.on_click(cx.listener(|v, _, w, cx| {
          if let Some(id) = v.tape.sequence_id.clone() {
            v.history_click(&id, Action::Resume {}, cx);
            if v.tape.historical.is_none() {
              v.close_outputs(cx);
            }
            v.focus_player(w, cx)
          }
        })))
      })
      .child(refresh.on_click(cx.listener(|v, _, w, cx| {
        if let Some(id) = v.tape.sequence_id.clone() {
          v.load_outputs(&id, cx);
          v.focus_player(w, cx);
        }
      })));
    let entity = cx.entity();
    let extra = panel.more || panel.failed;
    let list = uniform_list(
      gpui::SharedString::from(format!("output-list-{id}")),
      panel.entries.len() + usize::from(extra),
      move |rows, window, cx| {
        let v = entity.read(cx);
        let Some((name, h, p)) = v.visible_outputs().filter(|(name, _, _)| *name == id) else {
          return vec![];
        };
        if rows.end >= p.entries.len() {
          p.request(name, &h.path, &v.clips_dir, &entity, cx);
        }
        rows
          .map(|i| {
            if let Some(row) = p.entries.get(i) {
              let midpoint = row.clock.start.midpoint(row.clock.end);
              let at = row.clock.sample(midpoint).map_or(0, |s| s.file_ms);
              let poster = row
                .poster
                .as_ref()
                .and_then(|file| v.thumbnails.render_poster(file, at, window, cx));
              v.output_row(i, row, p, &entity, poster)
            } else {
              div()
                .h(px(84.))
                .w_full()
                .p_2()
                .text_color(rgb(MUTED))
                .child(if p.failed {
                  "Could not read renders. Try Refresh."
                } else {
                  "Checking local files…"
                })
            }
          })
          .collect()
      },
    )
    .track_scroll(scroll)
    .w_full()
    .flex_1()
    .min_h(px(0.));
    Some(
      div()
        .flex_1()
        .min_h(px(0.))
        .flex()
        .flex_col()
        .bg(rgb(BASE))
        .text_color(rgb(TEXT))
        .text_size(px(11.))
        .child(header)
        .when(panel.invalid != 0, |d| {
          d.child(
            div()
              .px_2()
              .py_1()
              .text_color(rgb(GOLD))
              .child(format!("{} unreadable render records", panel.invalid)),
          )
        })
        .when_else(
          panel.entries.is_empty() && !extra,
          |d| {
            d.child(
              div()
                .p_3()
                .text_color(rgb(MUTED))
                .child("No completed renders for this sequence."),
            )
          },
          |d| {
            d.child(
              div()
                .relative()
                .flex_1()
                .min_h(px(0.))
                .flex()
                .flex_col()
                .child(list)
                .child(workspace::scroll_indicator(&scroll.0.borrow().base_handle)),
            )
          },
        ),
    )
  }

  fn output_row(
    &self,
    index: usize,
    r: &Entry,
    panel: &Panel,
    entity: &Entity<Self>,
    poster: Option<Arc<gpui::RenderImage>>,
  ) -> Div {
    let (kind, icon) = match r.kind {
      Kind::Frame => ("Frame", Icon::Image),
      Kind::Range => ("Range", Icon::RenderShot),
      Kind::Export => ("Export", Icon::Export),
      Kind::Video => ("Video", Icon::RenderShot),
    };
    let (status, color, available) = match r.file_status {
      Local::Available => ("On disk", MUTED, true),
      Local::QuickMatch => ("Quick match", ACCENT, true),
      Local::Changed => ("File changed", GOLD, true),
      Local::Missing => ("Missing", GOLD, false),
      Local::Unsafe | Local::Unreadable => ("Unavailable", GOLD, false),
    };
    let mismatch = r.timeline_matches == Some(false);
    let (status, color) = if mismatch {
      ("Timeline differs", GOLD)
    } else {
      (status, color)
    };
    let view = studio::monitor_label(r.view);
    let span = if r.kind == Kind::Frame {
      format_time(r.clock.start)
    } else {
      format!(
        "{} – {}",
        format_time(r.clock.start),
        format_time(r.clock.end)
      )
    };
    let details = if r.kind == Kind::Frame {
      kind.to_owned()
    } else {
      format!("{kind} · {}", r.clock.frame_label())
    };
    let original = r.audio == Some(render::AudioMode::CopyMusic);
    let selected =
      panel.selected == Some((r.output_id, r.revision)) && self.tape.historical == Some(r.revision);
    let tip = format!(
      "Preview the input to {} at r{}\n{} · {} · {}×{} · {}\n{} · {}",
      r.output, r.revision, view, span, r.width, r.height, r.actor, details, status
    );
    let tip = if original {
      format!("{tip} · Original AAC")
    } else {
      tip
    };
    let tip = if mismatch {
      format!(
        "The saved timeline differs from r{}. Inspect that revision through History.\n{}",
        r.revision, r.output
      )
    } else {
      tip
    };
    let key = r.output_id;
    let weak = entity.downgrade();
    let picture = div()
      .flex_none()
      .w(px(68.))
      .h(px(40.))
      .rounded(px(3.))
      .bg(rgb(0x090b0d))
      .overflow_hidden()
      .flex()
      .items_center()
      .justify_center()
      .when_else(
        poster.is_some(),
        |d| d.children(poster.map(crate::review::fitted_frame)),
        |d| d.child(icon.glyph(MUTED)),
      );
    let actor = match r.actor.as_str() {
      "human" => "Human",
      "agent" => "Agent",
      _ => "Import",
    };
    let metadata = div()
      .flex_1()
      .min_w(px(0.))
      .flex()
      .flex_col()
      .gap(px(1.))
      .child(
        div()
          .flex()
          .gap_1()
          .items_center()
          .child(
            div()
              .text_color(rgb(ACCENT))
              .child(format!("r{}", r.revision)),
          )
          .child(
            div()
              .min_w(px(0.))
              .truncate()
              .child(format!("{}×{}", r.width, r.height)),
          ),
      )
      .child(
        div()
          .min_w(px(0.))
          .truncate()
          .child(if r.kind == Kind::Frame {
            format!("{span} · {view}")
          } else {
            span
          }),
      )
      .child(
        div()
          .min_w(px(0.))
          .truncate()
          .text_color(rgb(color))
          .child(format!(
            "{status} · {}",
            if original { "Original AAC" } else { actor }
          )),
      );
    let info = div()
      .id(("output-preview", index))
      .relative()
      .when(!mismatch, |d| d.cursor_pointer().role(gpui::Role::Button))
      .aria_label(tip.clone())
      .tooltip(hint(tip))
      .flex_1()
      .min_w(px(0.))
      .flex()
      .flex_col()
      .gap(px(2.))
      .child(
        div()
          .flex()
          .gap_1()
          .items_center()
          .child(icon.glyph(if selected { ACCENT } else { MUTED }))
          .child(
            div()
              .flex_1()
              .min_w(px(0.))
              .truncate()
              .child(r.output.clone()),
          ),
      )
      .child(
        div()
          .flex()
          .gap_2()
          .items_center()
          .child(picture)
          .child(metadata),
      );
    #[cfg(feature = "visual-tests")]
    let info = info.when(index < 2, |d| {
      d.child(self.measure_monitor(if index == 0 {
        "output-newest"
      } else {
        "output-second"
      }))
    });
    let info = info.when(!mismatch, |d| {
      d.on_click(move |_, w, cx| {
        let _ = weak.update(cx, |v, cx| {
          if let Some(id) = v.tape.sequence_id.clone() {
            v.history_click(&id, Action::PreviewOutput { output_id: key }, cx);
            v.focus_player(w, cx);
          }
        });
      })
    });
    let row = div()
      .h(px(84.))
      .w_full()
      .px_2()
      .flex()
      .gap_1()
      .items_center()
      .border_b_1()
      .border_color(rgb(BORDER))
      .when_else(
        selected,
        |d| d.bg(rgb(SELECTED)),
        |d| d.hover(|s| s.bg(rgb(RAISED))),
      )
      .child(info);
    let can_compare =
      r.timeline_matches == Some(true) && r.file_status == Local::QuickMatch && r.poster.is_some();
    let weak = entity.downgrade();
    let compare = icon_button(
      ("output-compare", index),
      Icon::Compare,
      selected && self.output_comparison().is_some(),
      if can_compare {
        "Compare the exported picture with its input revision"
      } else {
        "Comparison requires a verified local file and matching revision"
      },
    )
    .relative()
    .w(px(22.))
    .h(px(23.))
    .when_else(
      can_compare,
      |b| {
        b.on_click(move |_, w, cx| {
          let _ = weak.update(cx, |v, cx| {
            if let Some(id) = v.tape.sequence_id.clone() {
              v.history_click(&id, Action::CompareOutput { output_id: key }, cx);
              v.focus_player(w, cx);
            }
          });
        })
      },
      |b| b.opacity(0.35).cursor_default(),
    );
    #[cfg(feature = "visual-tests")]
    let compare = compare.when(index == 0, |b| {
      b.child(self.measure_monitor("output-compare-newest"))
    });
    let weak = entity.downgrade();
    let name = r.output.clone();
    let frame = r.kind == Kind::Frame;
    row.child(
      div()
        .flex()
        .flex_none()
        .flex_col()
        .gap_1()
        .child(compare)
        .child(
          icon_button(
            ("output-folder", index),
            Icon::Folder,
            false,
            if available {
              "Show the local file in Finder"
            } else {
              "Local render file unavailable"
            },
          )
          .w(px(22.))
          .h(px(23.))
          .when_else(
            available,
            |b| {
              b.on_click(move |_, _, cx| {
                let _ = weak.update(cx, |v, cx| {
                  if let Ok(path) = local_path(&v.clips_dir, &name, frame) {
                    cx.reveal_path(&path);
                  } else if let Some(id) = v.tape.sequence_id.clone() {
                    v.load_outputs(&id, cx);
                  }
                });
              })
            },
            |b| b.opacity(0.35).cursor_default(),
          ),
        ),
    )
  }
}
