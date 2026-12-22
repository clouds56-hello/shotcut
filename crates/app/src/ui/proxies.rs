//! Local movie preparation stays separate from resolution and camera framing.
use super::*;
use review_agent::ProxyCoverage;

const ROW_HEIGHT: f32 = 61.;
const VISIBLE_ROWS: usize = 4;

fn summary(inputs: review_media::PreviewInputs) -> Option<(&'static str, u32)> {
  match (inputs.proxies, inputs.originals, inputs.fallbacks) {
    (_, _, 1..) => Some(("Fallback", AMBER)),
    (1.., 1.., _) => Some(("Mixed", BLUE)),
    (1.., 0, _) => Some(("Proxy", MINT)),
    (0, 1.., _) => Some(("Original", SOFT)),
    _ => None,
  }
}

impl Review {
  pub(super) fn proxy_label(&self, reference: bool) -> Option<Div> {
    if self.proxies.local.summary.pieces.is_empty() {
      return None;
    }
    let (label, color) = summary(self.preview.inputs(reference)?)?;
    Some(card(
      label,
      color,
      if color == MINT { SELECTED } else { RAISED },
    ))
  }

  pub(super) fn proxy_button(&self, width: f32, cx: &mut Context<Self>) -> Stateful<Div> {
    let panel = &self.proxies;
    let current = self.preview.inputs(false).and_then(summary);
    let active = panel.open || panel.busy();
    let (label, color) = if panel.error.is_some() || panel.read_error.is_some() {
      ("Preview error", AMBER)
    } else if panel.clearing() {
      ("Clearing", BLUE)
    } else if panel.busy() {
      ("Preparing", BLUE)
    } else if self.model.reference.is_none() {
      current.unwrap_or(("Local previews", SOFT))
    } else {
      (
        "Local previews",
        if panel.enabled && !panel.local.summary.pieces.is_empty() {
          MINT
        } else {
          SOFT
        },
      )
    };
    icons::menu_trigger(
      "preview-files",
      "Local video proxies · Prepare, inspect or remove",
      panel.open,
    )
    .h(px(29.))
    .px(px(6.))
    .rounded(px(5.))
    .gap_1()
    .flex_none()
    .when(active, |b| b.bg(rgb(SELECTED)))
    .hover(|s| s.bg(rgb(HOVER)))
    .child(
      self.trace_control(
        "proxy-menu",
        div()
          .size(px(16.))
          .child(Icon::Proxy.draw(color, 16.))
          .when(!panel.local.summary.interrupted.is_empty(), |b| {
            b.child(
              div()
                .absolute()
                .top(px(-2.))
                .right(px(-3.))
                .size(px(6.))
                .rounded_full()
                .bg(rgb(AMBER)),
            )
          }),
      ),
    )
    .when(
      self.model.reference.is_none()
        && current.is_some()
        && !panel.local.summary.pieces.is_empty()
        && (width > 690. || width > 560. && self.model.source.is_none() && !self.model.observing())
        && !self.preview.showing_transition(),
      |b| b.child(strong(label, color, 11.)),
    )
    .on_click(cx.listener(|v, _, _, c| {
      v.sequence_menu = false;
      v.quality_menu = false;
      v.proxies.show(&v.model);
      c.notify();
    }))
  }

  fn proxy_action(
    &self,
    key: impl Into<String>,
    glyph: Icon,
    name: &str,
    color: u32,
    action: Action,
    cx: &mut Context<Self>,
  ) -> Stateful<Div> {
    let key = key.into();
    clickable(SharedString::from(key.clone()), name.to_owned())
      .size(px(29.))
      .flex_none()
      .justify_center()
      .rounded(px(5.))
      .hover(|s| s.bg(rgb(HOVER)))
      .child(self.trace_control(key, div().size(px(16.)).child(glyph.draw(color, 16.))))
      .on_click(cx.listener(move |v, _, w, c| v.apply(action.clone(), w, c)))
  }

  fn proxy_target(&self, cx: &mut Context<Self>) -> Div {
    let p = &self.proxies;
    let Some(id) = p.target.as_ref() else {
      return column()
        .p_2()
        .gap_1()
        .child(strong("Select a clip or shot", TEXT, 12.))
        .child(txt("Recordings stay in their original folder", SOFT, 11.));
    };
    let kind = if self.model.project.clip(id).is_ok() {
      "Clip"
    } else {
      "Shot"
    };
    let info = &p.local.summary;
    let usage = info.selections.get(id);
    let owned = usage.is_some();
    let shared = usage.map_or(0, |u| u.shared_bytes);
    let private = usage.map_or(0, |u| u.exclusive_bytes);
    let valid = usage.is_none_or(|u| u.missing == 0);
    let covered = p.coverage == ProxyCoverage::Full;
    let has_video = p.coverage != ProxyCoverage::NoVideo;
    let partial = p.coverage == ProxyCoverage::Partial;
    let caption = if !valid {
      "Missing preview · Prepare again".to_owned()
    } else if has_video && (!covered && owned || partial) {
      if partial {
        "Partial · Prepare remaining video".into()
      } else {
        "Trim changed · Prepare again".into()
      }
    } else if covered && !owned {
      "Video available from another selection".into()
    } else if shared > 0 {
      if private == 0 {
        format!("{} shared", byte_count(shared))
      } else {
        format!(
          "{} here · {} shared",
          byte_count(private),
          byte_count(shared)
        )
      }
    } else if owned {
      format!("{} on this Mac", byte_count(private))
    } else if !has_video {
      "No video in this selection".to_owned()
    } else {
      format!("Up to {} px · On this Mac", review_media::PROXY_EDGE)
    };
    let mut section = row()
      .gap_1()
      .px_2()
      .py_2()
      .w_full()
      .rounded(px(5.))
      .bg(rgb(PANEL))
      .child(
        column()
          .flex_1()
          .gap(px(3.))
          .child(txt(kind, SOFT, 11.))
          .child(strong(self.model.label(id), TEXT, 13.))
          .child(txt(caption, if valid { SOFT } else { AMBER }, 11.)),
      );
    if !p.busy() {
      if has_video && p.read_error.is_none() {
        section = section.child(self.proxy_action(
          "proxy-prepare",
          if owned { Icon::Refresh } else { Icon::Prepare },
          if owned {
            "Check and prepare missing video"
          } else if covered {
            "Keep this shared video for the selection"
          } else {
            "Prepare video for this selection"
          },
          MINT,
          Action::StartProxies {
            token: self.model.status.token,
            ids: vec![id.clone()],
          },
          cx,
        ));
      }
      if owned {
        section = section.child(self.proxy_action(
          "proxy-clear",
          Icon::Trash,
          "Remove this selection’s proxies",
          SOFT,
          Action::RemoveProxies {
            generation: info.generation,
            ids: vec![id.clone()],
          },
          cx,
        ));
      }
    }
    section
  }

  fn proxy_feedback(&self, cx: &mut Context<Self>) -> Div {
    let p = &self.proxies;
    if p.busy() {
      let mut bar = row().gap_1().px_2().w_full().min_h(px(32.));
      if let Some(state) = &p.progress
        && state.total > 0
      {
        let start = state.window.start.as_seconds();
        let portion =
          (state.at.as_seconds() - start) / (state.window.end.as_seconds() - start).max(0.0001);
        let position = ((state.piece - 1) as f64 + portion) / state.total as f64;
        let fraction = position.clamp(0.0, 1.0) as f32;
        bar = bar.child(
          column()
            .flex_1()
            .gap_1()
            .child(
              row()
                .gap_1()
                .child(strong(
                  format!("Preparing  {} / {}", state.piece, state.total),
                  BLUE,
                  11.,
                ))
                .child(space())
                .child(mono(format!("{:.0}%", fraction * 100.), SOFT, 11.)),
            )
            .child(
              div()
                .h(px(3.))
                .rounded(px(2.))
                .w_full()
                .bg(rgb(EDGE))
                .child(
                  div()
                    .h_full()
                    .rounded(px(2.))
                    .w(gpui::relative(fraction))
                    .bg(rgb(BLUE)),
                ),
            ),
        );
      } else {
        bar = bar
          .child(txt(
            if p.can_cancel() {
              "Checking selected video…"
            } else {
              "Updating local previews…"
            },
            BLUE,
            12.,
          ))
          .child(space());
      }
      if p.can_cancel()
        && let Some(job) = p.job()
      {
        bar = bar.child(self.proxy_action(
          "proxy-cancel",
          Icon::Close,
          "Cancel preparation",
          TEXT,
          Action::CancelProxies { job },
          cx,
        ));
      }
      return bar;
    }
    let message = if let Some(issue) = p.read_error.as_ref().or(p.error.as_ref()) {
      Some((issue.clone(), AMBER))
    } else if [true, false]
      .into_iter()
      .filter_map(|side| self.preview.inputs(side))
      .any(|i| i.fallbacks > 0)
    {
      Some(("Preview unavailable. Using the original.".into(), AMBER))
    } else {
      p.message.as_ref().map(|s| (s.clone(), SOFT))
    };
    column().when_some(message, |b, (text, color)| {
      b.child(
        div()
          .px_2()
          .text_size(px(11.))
          .text_color(rgb(color))
          .child(text),
      )
    })
  }

  fn stored_selection(
    &self,
    id: &review_core::Id,
    usage: &review_agent::ProxyUsage,
    cx: &mut Context<Self>,
  ) -> Div {
    let p = &self.proxies;
    let m = &self.model;
    let kind = if m.project.clip(id).is_ok() {
      Some("Clip")
    } else if m.project.shot(id).is_ok() {
      Some("Shot")
    } else {
      None
    };
    let label = if kind.is_some() {
      m.label(id)
    } else {
      id.to_string()
    };
    let selected = p.target.as_ref() == Some(id);
    let available = usage.missing == 0;
    let tint = if !available || kind.is_none() {
      AMBER
    } else if selected {
      MINT
    } else {
      SOFT
    };
    let mut size = if usage.exclusive_bytes == 0 && usage.shared_bytes > 0 {
      format!("{} shared", byte_count(usage.shared_bytes))
    } else {
      format!("Frees {}", byte_count(usage.exclusive_bytes))
    };
    if usage.exclusive_bytes > 0 && usage.shared_bytes > 0 {
      size.push_str(&format!(" · {} shared", byte_count(usage.shared_bytes)));
    }
    if !available {
      size.push_str(" · Missing");
    }
    let mut row = row()
      .h(px(ROW_HEIGHT))
      .w_full()
      .gap_1()
      .px(px(5.))
      .border_b_1()
      .border_color(rgb(EDGE))
      .when(selected, |b| b.bg(rgb(SELECTED)))
      .child(
        column()
          .flex_1()
          .gap(px(2.))
          .child(strong(label.clone(), TEXT, 12.))
          .child(txt(
            kind.map_or_else(|| "Not in this edit".into(), |k| format!("{k} · {id}")),
            tint,
            11.,
          ))
          .child(txt(size, if available { SOFT } else { AMBER }, 11.)),
      );
    if !p.busy() && p.read_error.is_none() {
      let hint = if usage.shared_bytes > 0 {
        format!("Remove previews for {label} ({id}) · Keep shared video")
      } else {
        format!("Remove previews for {label} ({id})")
      };
      row = row.child(self.proxy_action(
        format!("proxy-drop-{id}"),
        Icon::Trash,
        &hint,
        SOFT,
        Action::RemoveProxies {
          generation: p.local.summary.generation,
          ids: vec![id.clone()],
        },
        cx,
      ));
    }
    row
  }

  fn storage_browser(&self, cx: &mut Context<Self>) -> Div {
    let p = &self.proxies;
    let count = p.entries.len();
    let body = column().w_full().gap_1().child(
      row()
        .h(px(29.))
        .gap_1()
        .child(
          clickable("proxy-storage-back", "Back to local preview controls")
            .size(px(28.))
            .rounded(px(4.))
            .justify_center()
            .hover(|s| s.bg(rgb(HOVER)))
            .child(self.trace_control(
              "proxy-storage-back",
              div().size(px(15.)).child(Icon::Back.draw(TEXT, 15.)),
            ))
            .on_click(cx.listener(|v, _, _, c| {
              v.proxies.browse(false);
              c.notify();
            })),
        )
        .child(strong("Stored selections", TEXT, 12.))
        .child(space())
        .when(count > 0, |b| {
          let range = if count > VISIBLE_ROWS {
            let offset = f32::from(p.scroll.0.borrow().base_handle.offset().y);
            let index = ((-offset / ROW_HEIGHT).round() as usize).min(count - VISIBLE_ROWS);
            format!("{}–{} / {count}", index + 1, index + VISIBLE_ROWS)
          } else {
            count.to_string()
          };
          b.child(mono(range, SOFT, 11.).pr_1())
        }),
    );
    if count == 0 {
      if p.read_error.is_some() || p.message.is_some() || p.busy() {
        return body;
      }
      return body.child(txt("No previews stored on this Mac", SOFT, 12.).p_2());
    }
    let list = gpui::uniform_list(
      "local-storage-owners",
      count,
      cx.processor(|v, range: std::ops::Range<usize>, _, cx| {
        let p = &v.proxies;
        range
          .filter_map(|i| {
            let id = p.entries.get(i)?;
            Some(v.stored_selection(id, p.local.summary.selections.get(id)?, cx))
          })
          .collect::<Vec<_>>()
      }),
    )
    .track_scroll(&p.scroll)
    .size_full();
    body
      .child(
        div()
          .bg(rgb(PANEL))
          .rounded(px(4.))
          .overflow_hidden()
          .h(px(ROW_HEIGHT * count.min(VISIBLE_ROWS) as f32))
          .child(list),
      )
      .when(count > 1 && p.message.is_none() && !p.busy(), |b| {
        b.child(
          txt(
            "Shared video stays until its last use is removed.",
            SOFT,
            11.,
          )
          .px_1(),
        )
      })
  }

  pub(super) fn proxy_choices(&self, right: f32, cx: &mut Context<Self>) -> Div {
    let p = &self.proxies;
    let owners = &p.local.summary.selections;
    let summary = &p.local.summary;
    let size = byte_count(if p.browsing {
      summary.bytes
    } else {
      summary.bytes.saturating_add(summary.interrupted_bytes)
    });
    let mut panel = column()
      .absolute()
      .top(px(91.))
      .right(px(right + 12.))
      .w(px(305.))
      .p(px(6.))
      .gap(px(5.))
      .bg(rgb(RAISED))
      .border_1()
      .border_color(rgb(EDGE))
      .rounded(px(8.))
      .shadow_lg()
      .occlude()
      .child(
        row()
          .w_full()
          .px_2()
          .h(px(28.))
          .gap_2()
          .child(Icon::Proxy.draw(MINT, 16.))
          .child(strong(
            if p.browsing {
              "Prepared video"
            } else {
              "Local video proxies"
            },
            TEXT,
            13.,
          ))
          .child(space())
          .child(mono(size, SOFT, 11.)),
      )
      .child(if p.browsing {
        self.storage_browser(cx)
      } else {
        self.proxy_target(cx)
      })
      .child(self.proxy_feedback(cx));
    let mut toggle = row().gap_1().w_full();
    for (key, caption, enabled) in [
      ("proxy-auto", "Use proxies", true),
      ("proxy-bypass", "Originals only", false),
    ] {
      let active = enabled == p.enabled;
      toggle = toggle.child(
        clickable(
          key,
          if enabled {
            "Use proxies for prepared video"
          } else {
            "Always read original recordings"
          },
        )
        .flex_1()
        .h(px(28.))
        .justify_center()
        .rounded(px(5.))
        .bg(rgb(if active { SELECTED } else { PANEL }))
        .hover(|s| s.bg(rgb(HOVER)))
        .child(self.trace_control(key, strong(caption, if active { MINT } else { SOFT }, 12.)))
        .on_click(cx.listener(move |v, _, w, c| v.apply(Action::UseProxies { enabled }, w, c))),
      );
    }
    if !p.browsing {
      panel = panel.child(toggle).child(
        column()
          .px_2()
          .gap(px(3.))
          .child(txt("Only prepared intervals use local video.", SOFT, 11.))
          .child(txt("Audio and exports use originals.", SOFT, 11.)),
      );
    }
    let leftovers = &p.local.summary.interrupted;
    if !p.browsing && !p.busy() && !leftovers.is_empty() {
      let total = summary.interrupted_bytes;
      panel = panel.child(
        row()
          .w_full()
          .pl_2()
          .gap_1()
          .border_t_1()
          .border_color(rgb(EDGE))
          .pt_1()
          .child(txt(
            count_label(leftovers.len(), "interrupted job"),
            AMBER,
            12.,
          ))
          .child(space())
          .when(total > 0, |b| b.child(mono(byte_count(total), SOFT, 11.)))
          .child(self.proxy_action(
            "proxy-recover",
            Icon::Trash,
            "Remove unfinished files from interrupted jobs",
            AMBER,
            Action::DiscardInterruptedProxies {
              generation: p.local.summary.generation,
              jobs: leftovers.iter().map(|t| t.job).collect(),
            },
            cx,
          )),
      );
    }
    if !p.browsing && !owners.is_empty() && !p.busy() {
      let mut footer = row()
        .w_full()
        .pl_2()
        .gap_1()
        .border_t_1()
        .border_color(rgb(EDGE))
        .pt_1();
      if p.confirm_all {
        footer = footer
          .child(strong("Clear all project proxies?", AMBER, 12.))
          .child(space())
          .child(
            icon("proxy-keep", Icon::Close, "Keep project proxies", false).on_click(cx.listener(
              |v, _, _, c| {
                v.proxies.confirm_all = false;
                c.notify();
              },
            )),
          )
          .child(self.proxy_action(
            "proxy-remove-all",
            Icon::Check,
            "Confirm removal of all local video proxies",
            AMBER,
            Action::RemoveProxies {
              generation: p.local.summary.generation,
              ids: owners.keys().cloned().collect(),
            },
            cx,
          ));
      } else {
        footer = footer
          .child(
            clickable("proxy-storage", "Browse stored selections and shared space")
              .flex_1()
              .min_w_0()
              .h(px(29.))
              .gap_1()
              .rounded(px(5.))
              .hover(|s| s.bg(rgb(HOVER)))
              .child(self.trace_control(
                "proxy-storage",
                txt(
                  format!("{} in this project", count_label(owners.len(), "selection")),
                  MINT,
                  12.,
                ),
              ))
              .child(Icon::Arrow.draw(MINT, 14.))
              .on_click(cx.listener(|v, _, _, c| {
                v.proxies.browse(true);
                c.notify();
              })),
          )
          .child(
            clickable("proxy-clear-all", "Clear all project proxies")
              .size(px(29.))
              .justify_center()
              .rounded(px(5.))
              .hover(|s| s.bg(rgb(HOVER)))
              .child(self.trace_control(
                "proxy-clear-all",
                div().size(px(16.)).child(Icon::Trash.draw(SOFT, 16.)),
              ))
              .on_click(cx.listener(|v, _, _, c| {
                v.proxies.confirm_all = true;
                c.notify();
              })),
          );
      }
      panel = panel.child(footer);
    }

    div()
      .absolute()
      .inset_0()
      .child(div().absolute().inset_0().occlude().on_mouse_down(
        MouseButton::Left,
        cx.listener(|v, _, _, c| {
          v.proxies.close();
          c.stop_propagation();
          c.notify();
        }),
      ))
      .child(panel)
  }
}
