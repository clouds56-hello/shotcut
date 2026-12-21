//! Local movie preparation stays separate from resolution and camera framing.
use super::*;
use review_agent::ProxyCoverage;

fn disk(n: u64) -> String {
  if n >= 1_000_000_000 {
    format!("{:.2} GB", n as f64 / 1e9)
  } else if n >= 1_000_000 {
    format!("{:.1} MB", n as f64 / 1e6)
  } else if n > 0 {
    format!("{} KB", n.div_ceil(1000))
  } else {
    "0 B".into()
  }
}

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
    clickable("preview-files", format!("Local video proxies · {label}"))
      .h(px(29.))
      .px(px(6.))
      .rounded(px(5.))
      .gap_1()
      .flex_none()
      .when(active, |b| b.bg(rgb(SELECTED)))
      .hover(|s| s.bg(rgb(HOVER)))
      .child(self.trace_control(
        "proxy-menu",
        div().size(px(16.)).child(Icon::Proxy.draw(color, 16.)),
      ))
      .when(
        self.model.reference.is_none()
          && current.is_some()
          && !panel.local.summary.pieces.is_empty()
          && (width > 600. || width > 480. && self.model.source.is_none())
          && self.model.overlap().is_none(),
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
    key: &'static str,
    glyph: Icon,
    name: &str,
    color: u32,
    action: Action,
    cx: &mut Context<Self>,
  ) -> Stateful<Div> {
    clickable(key, name.to_owned())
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
    let mut owned = false;
    let mut shared = 0;
    let mut private = 0;
    let mut valid = true;
    for item in &info.pieces {
      if item.owners.contains(id) {
        owned = true;
        valid &= item.available;
        if item.owners.len() == 1 {
          private += item.bytes;
        } else {
          shared += item.bytes;
        }
      }
    }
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
        format!("{} shared", disk(shared))
      } else {
        format!("{} here · {} shared", disk(private), disk(shared))
      }
    } else if owned {
      format!("{} on this Mac", disk(private))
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

  pub(super) fn proxy_choices(&self, right: f32, cx: &mut Context<Self>) -> Div {
    let p = &self.proxies;
    let owners = p.owners();
    let size = disk(p.local.summary.bytes);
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
          .child(strong("Local video proxies", TEXT, 13.))
          .child(space())
          .child(mono(size, SOFT, 11.)),
      )
      .child(self.proxy_target(cx))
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
    panel = panel.child(toggle).child(
      column()
        .px_2()
        .gap(px(3.))
        .child(txt("Only prepared intervals use local video.", SOFT, 11.))
        .child(txt("Audio and exports use originals.", SOFT, 11.)),
    );
    if !owners.is_empty() && !p.busy() {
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
              ids: owners.into_iter().collect(),
            },
            cx,
          ));
      } else {
        footer = footer
          .child(txt(
            format!("{} in this project", count_label(owners.len(), "selection")),
            TEXT,
            12.,
          ))
          .child(space())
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
