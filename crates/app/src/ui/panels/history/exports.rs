//! Export history is a read-only selection of the snapshots that made the
//! movies. It stays independent of the active branch and working file.
use super::*;
use review_store::{Delivery, HistoryInfo, OriginKind};
use uuid::Uuid;

fn local_time(ms: i64) -> String {
  jiff::Timestamp::from_millisecond(ms)
    .map(|ts| {
      ts.to_zoned(jiff::tz::TimeZone::system())
        .strftime("%Y-%m-%d  %H:%M")
        .to_string()
    })
    .unwrap_or_else(|_| "Unknown date".into())
}

impl Review {
  pub(super) fn exports_link(&self, info: &HistoryInfo, cx: &mut Context<Self>) -> Div {
    let count = info.deliveries.len();
    let link = clickable("all-exports", "Browse the sources of exported movies")
      .w_full()
      .gap_2()
      .px_3()
      .h(px(43.))
      .border_b_1()
      .border_color(rgb(EDGE))
      .hover(|s| s.bg(rgb(HOVER)))
      .child(Icon::Video.draw(BLUE, 16.))
      .child(strong("Exports", TEXT, 13.))
      .child(card(count.to_string(), BLUE, RAISED))
      .child(space())
      .child(Icon::Arrow.draw(SOFT, 15.))
      .on_click(cx.listener(|v, _, w, c| v.apply(Action::ExportsPanel { open: true }, w, c)));
    self.trace_control("all-exports", div().flex_none().child(link))
  }

  pub(in crate::ui::panels) fn exports_panel(&self, cx: &mut Context<Self>) -> Div {
    let search = &self.versions.movie;
    let count = search.count(self.model.info.as_ref());
    let available = !search.busy() && self.model.info.is_some();
    let find = icon(
      "find-movie",
      Icon::Find,
      "Choose a movie to find its saved edit",
      search.filtering(),
    )
    .size(px(24.))
    .when(!available, |b| b.opacity(0.42).cursor_default())
    .when(available, |b| {
      b.on_click(cx.listener(|view, _, _, cx| view.choose_movie(cx)))
    });
    let mut panel = column()
      .flex_1()
      .child(
        section()
          .child(
            row()
              .gap_2()
              .child(
                self.trace_control(
                  "exports-back",
                  div().flex_none().child(
                    button(
                      cx,
                      "exports-back",
                      Icon::Back,
                      "Back to history",
                      false,
                      Action::ExportsPanel { open: false },
                    )
                    .size(px(24.)),
                  ),
                ),
              )
              .child(strong("Exports", TEXT, 13.))
              .child(space())
              .child(card(format!("{count}"), BLUE, RAISED))
              .child(find),
          )
          .when_some(
            search.label.as_ref().filter(|_| !search.saving),
            |s, name| {
              s.child(
                row()
                  .gap_1()
                  .child(Icon::Video.draw(BLUE, 14.))
                  .child(strong(name.clone(), TEXT, 12.).flex_1())
                  .when(available && search.confirming.is_none(), |r| {
                    let refresh = icon(
                      "recheck-movie",
                      Icon::Refresh,
                      "Check this movie against the latest exports",
                      false,
                    )
                    .size(px(22.))
                    .on_click(cx.listener(|v, _, _, c| v.recheck_movie(c)));
                    r.child(self.trace_control("recheck-movie", div().flex_none().child(refresh)))
                  })
                  .child(
                    self.trace_control(
                      "clear-movie",
                      div().flex_none().child(
                        button(
                          cx,
                          "clear-movie",
                          Icon::Close,
                          "Clear the movie search",
                          false,
                          Action::ClearMovieMatch {},
                        )
                        .size(px(22.)),
                      ),
                    ),
                  ),
              )
            },
          )
          .when(search.label.is_none(), |s| {
            s.child(detail("Compare a saved edit or find one by its movie."))
          }),
      )
      .when(self.versions.busy() || self.versions.error.is_some(), |s| {
        s.children(self.history_feedback())
      })
      .when_some(
        search
          .recovered
          .filter(|_| search.error.is_none() && !search.busy() && search.confirming.is_none()),
        |s, id| {
          s.child(
            section().child(
              detail(format!(
                "Recovered export {}",
                &id.simple().to_string()[..8]
              ))
              .text_color(rgb(MINT)),
            ),
          )
        },
      );
    if search.busy() {
      return panel.child(section().child(detail(if search.picking {
        "Choosing a movie…"
      } else if search.saving {
        "Checking the file and restoring its record…"
      } else {
        "Checking the movie…"
      })));
    }
    if let Some(error) = &search.error {
      return panel.child(section().child(detail(error.clone()).text_color(rgb(AMBER))));
    }
    if self.model.info.is_none() {
      return panel.child(section().child(detail(
        "History offline. Reconnect the project to see its exports.",
      )));
    }
    if let Some(record) = search.confirming.and_then(|id| search.interrupted(id)) {
      return panel.child(self.recovery_prompt(record, cx));
    }
    if search.needs_full {
      panel = panel.child(
        section().child(
          detail("A newer export needs a full check. Use Refresh beside the file name.")
            .text_color(rgb(AMBER)),
        ),
      );
      if count == 0 {
        return panel;
      }
    }
    if search.filtering() && count == 0 {
      return panel.child(section().child(detail("No export matches this file.")));
    }
    if count == 0 {
      return panel.child(section().child(detail(
        "No exports recorded. Include this project when exporting a movie to save its edit here.",
      )));
    }
    let list = gpui::uniform_list(
      "export-list",
      count,
      cx.processor(move |v, range: std::ops::Range<usize>, _, c| {
        let Some(info) = v.model.info.as_ref() else {
          return Vec::new();
        };
        range
          .filter_map(|i| {
            v.versions
              .movie
              .row(info, i)
              .map(|(record, complete)| v.export_row(record, complete, c))
          })
          .collect::<Vec<_>>()
      }),
    )
    .track_scroll(&self.versions.export_scroll)
    .size_full();
    panel = panel.child(div().flex_1().min_h_0().child(list));
    panel
  }

  fn recovery_prompt(&self, d: &Delivery, cx: &mut Context<Self>) -> Stateful<Div> {
    let id = d.id;
    let detail_text = if d.identity.sha256.is_some() {
      "Check the entire file again and add this record to project history?"
    } else {
      "Only sampled data is available. Check those samples again and add this record to project history?"
    };
    let agree = clickable("recover-export", "Recover this record in project history")
      .h(px(27.))
      .px_2()
      .gap_1()
      .rounded(px(5.))
      .bg(rgb(SELECTED))
      .hover(|b| b.bg(rgb(HOVER)))
      .child(Icon::Check.draw(MINT, 15.))
      .child(strong("Recover record", MINT, 12.))
      .on_click(cx.listener(move |v, _, _, cx| v.recover_export(id, cx)));
    let cancel = icon(
      "cancel-recovery",
      Icon::Close,
      "Cancel and leave history unchanged",
      false,
    )
    .on_click(cx.listener(|v, _, _, cx| {
      v.versions.movie.confirming = None;
      cx.notify()
    }));
    column()
      .flex_1()
      .id("confirm-recovery-scroll")
      .overflow_y_scroll()
      .child(
        section()
          .gap_2()
          .child(strong(d.name.clone(), TEXT, 13.))
          .child(txt(
            format!(
              "{} · {}",
              local_time(d.created_ms),
              &id.simple().to_string()[..8]
            ),
            SOFT,
            11.,
          ))
          .child(detail(detail_text))
          .child(detail("Your movie and working file stay unchanged."))
          .child(
            row()
              .gap_1()
              .child(self.trace_control("recover-export", div().flex_none().child(agree)))
              .child(self.trace_control("cancel-recovery", div().flex_none().child(cancel))),
          ),
      )
  }

  fn export_row(&self, d: &Delivery, complete: bool, cx: &mut Context<Self>) -> Div {
    let id = d.id;
    let short = &id.simple().to_string()[..8];
    let date = local_time(d.created_ms);
    let title = match d.kind {
      OriginKind::Working => "Working file",
      OriginKind::Revision => "Revision",
      OriginKind::Base => "Working base",
      OriginKind::Rebase => "Combined edit",
      OriginKind::Delivery => "Earlier export",
      OriginKind::Thread => "Review thread",
    };
    let filtered = self.versions.movie.filtering();
    let (digest, color, detail) = match (filtered, d.identity.sha256.is_some()) {
      (true, true) => (
        "Full match",
        MINT,
        "The entire movie matches its recorded digest.",
      ),
      (true, false) => (
        "Sample only",
        AMBER,
        "Size and samples match. Other bytes may differ.",
      ),
      (false, true) => (
        "Full hash",
        SOFT,
        "A digest of the whole movie is available.",
      ),
      (false, false) => (
        "Sampled hash",
        SOFT,
        "Only the size and selected bytes can be verified.",
      ),
    };
    let origin = match (d.kind, d.changed) {
      (OriginKind::Revision, _) => "As published".to_owned(),
      (_, 0) => "Same as base".to_owned(),
      _ => format!("{} changed", count_label(d.changed, "object")),
    };
    let dimensions = format!(
      "{}×{}  ·  {}  ·  {} fps",
      d.size.width,
      d.size.height,
      elapsed(d.duration),
      format!("{:.3}", 1. / d.frame_duration.as_seconds())
        .trim_end_matches('0')
        .trim_end_matches('.')
    );
    let verb = if complete {
      "Compare the edit for"
    } else {
      "Review interrupted export for"
    };
    let label = format!("{verb} {} · {date} · {short}    {detail}", d.name);
    let key = format!("export-{id}");
    let line = clickable(SharedString::from(key.clone()), label)
      .h(px(113.))
      .px_3()
      .w_full()
      .flex_none()
      .gap(px(4.))
      .border_b_1()
      .border_color(rgb(EDGE))
      .hover(|s| s.bg(rgb(HOVER)))
      .child(
        column()
          .flex_1()
          .gap(px(3.))
          .child(
            row()
              .gap_1()
              .child(strong(d.name.clone(), TEXT, 13.))
              .child(space())
              .when(complete, |r| r.child(Icon::Compare.draw(BLUE, 15.)))
              .when(!complete, |r| {
                r.child(card("Pending", AMBER, RAISED))
                  .child(Icon::Arrow.draw(AMBER, 15.))
              }),
          )
          .child(
            row()
              .gap_1()
              .child(txt(date, SOFT, 11.))
              .child(space())
              .child(mono(short.to_string(), BLUE, 10.)),
          )
          .child(txt(dimensions, SOFT, 11.))
          .child(txt(
            format!("{title}  ·  {}", self.model.revision_name(d.base)),
            SOFT,
            11.,
          ))
          .child(
            row()
              .gap_1()
              .child(txt(origin, DIM, 11.))
              .child(space())
              .child(txt(digest, color, 11.)),
          ),
      )
      .on_click(cx.listener(move |v, _, w, c| {
        if complete {
          v.apply(Action::CompareDelivery { id }, w, c)
        } else {
          v.versions.movie.confirming = Some(id);
          c.notify();
        }
      }));
    self.trace_control(key, div().w_full().flex_none().child(line))
  }

  pub(super) fn export_reference(
    &self,
    id: &Id,
    base: Uuid,
    created: i64,
    cx: &mut Context<Self>,
  ) -> Div {
    let m = &self.model;
    let name = m
      .reference
      .as_ref()
      .and_then(|r| r.project.get(id).ok())
      .map_or_else(|| id.to_string(), |e| e.name.clone());
    let back = id.clone();
    let jump = m.source.is_some() || m.sequence.as_ref() != Some(id);
    column()
      .flex_none()
      .gap_1()
      .child(
        row()
          .gap_1()
          .child(strong(name, BLUE, 12.))
          .child(space())
          .when(jump, |row| {
            row.child(
              button(
                cx,
                "export-original",
                Icon::Video,
                "Return to the exported sequence",
                false,
                Action::VisitReference {
                  sequence: back,
                  at: Time::ZERO,
                },
              )
              .size(px(22.)),
            )
          }),
      )
      .child(txt(
        format!("{}  ·  {}", local_time(created), m.revision_name(base)),
        SOFT,
        11.,
      ))
      .child(detail(
        "A replays the saved edit from its sources. B follows the live file.",
      ))
  }
}
